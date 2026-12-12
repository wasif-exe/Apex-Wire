#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::needless_range_loop)]
use std::env;
use std::fs::File;
use std::process;
use std::time::Instant;
use aw_exchange::itch::parse_itch_message;
use aw_exchange::lob::LimitOrderBook;
use aw_exchange::order::{EventKind, MarketEvent, Side};
use dem_core::alpha::evaluate_alpha;
use dem_core::types::{DemConfig, LocateState, SignalAction, MAX_LOCATES};
use memmap2::MmapOptions;

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct SimulatedOrder {
    order_token: u64,
    locate: u16,
    price: u32,
    shares: u32,
    remaining: u32,
    side: Side,
    live_time_ns: u64,
    ahead_volume: u64,
    active: bool,
}

impl Default for SimulatedOrder {
    fn default() -> Self {
        Self {
            order_token: 0,
            locate: 0,
            price: 0,
            shares: 0,
            remaining: 0,
            side: Side::Buy,
            live_time_ns: 0,
            ahead_volume: 0,
            active: false,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy)]
struct TradeFill {
    timestamp_ns: u64,
    locate: u16,
    side: Side,
    price: u32,
    shares: u32,
    pnl_delta: f64,
}

struct LocateAccounting {
    symbol: [u8; 8],
    position: i32,
    cash: f64,
    realized_pnl: f64,
    total_volume: u64,
    total_trades: u64,
    winning_trades: u64,
    losing_trades: u64,
    last_mid: f64,
    avg_entry_price: f64,
}

impl Default for LocateAccounting {
    fn default() -> Self {
        Self {
            symbol: [b' '; 8],
            position: 0,
            cash: 0.0,
            realized_pnl: 0.0,
            total_volume: 0,
            total_trades: 0,
            winning_trades: 0,
            losing_trades: 0,
            last_mid: 0.0,
            avg_entry_price: 0.0,
        }
    }
}

fn symbol_to_string(sym: &[u8; 8]) -> String {
    let s = String::from_utf8_lossy(sym);
    s.trim().to_string()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut file_path = "data/07302019.NASDAQ_ITCH50".to_string();
    let mut max_msgs: u64 = 0;
    let mut ofi_threshold: i64 = 300;
    let mut mp_delta_threshold: f64 = 1.0;
    let mut max_pos: i32 = 2000;
    let mut order_shares: u32 = 100;
    let mut transit_latency_ns: u64 = 5_000;
    let mut target_locate: Option<u16> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--max-msgs" if i + 1 < args.len() => {
                max_msgs = args[i + 1].parse().unwrap_or(0);
                i += 2;
            }
            "--ofi" if i + 1 < args.len() => {
                ofi_threshold = args[i + 1].parse().unwrap_or(300);
                i += 2;
            }
            "--mp-delta" if i + 1 < args.len() => {
                mp_delta_threshold = args[i + 1].parse().unwrap_or(1.0);
                i += 2;
            }
            "--max-pos" if i + 1 < args.len() => {
                max_pos = args[i + 1].parse().unwrap_or(2000);
                i += 2;
            }
            "--shares" if i + 1 < args.len() => {
                order_shares = args[i + 1].parse().unwrap_or(100);
                i += 2;
            }
            "--latency-ns" if i + 1 < args.len() => {
                transit_latency_ns = args[i + 1].parse().unwrap_or(5_000);
                i += 2;
            }
            "--locate" if i + 1 < args.len() => {
                target_locate = Some(args[i + 1].parse().unwrap_or(0));
                i += 2;
            }
            "--file" if i + 1 < args.len() => {
                file_path = args[i + 1].clone();
                i += 2;
            }
            arg if !arg.starts_with("--") => {
                file_path = arg.to_string();
                i += 1;
            }
            _ => i += 1,
        }
    }

    println!();
    println!("  +=============================================================================+");
    println!("  |           D E M   (D E U S   E X   M A C H I N A)   B A C K T E S T         |");
    println!("  |                                                                             |");
    println!("  |   Zero-Allocation Full-Tape Order Queue Simulation & PnL Accounting Engine  |");
    println!("  |   Alpha: Cont-Kukanov-Stoikov OFI + Microprice Deltas                       |");
    println!("  |   Execution: FIFO Order Book Queue Simulation with Transit Latency          |");
    println!("  +=============================================================================+");
    println!();
    println!("  [1/4] Opening NASDAQ ITCH 5.0 binary tape: {}", file_path);

    let file = match File::open(&file_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[error] cannot open file {}: {}", file_path, e);
            process::exit(1);
        }
    };
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    println!("        File Size         : {} bytes ({:.2} GB)", file_len, file_len as f64 / (1024.0 * 1024.0 * 1024.0));
    println!("        Transit Latency   : {} ns ({:.2} µs)", transit_latency_ns, transit_latency_ns as f64 / 1000.0);
    println!("        OFI Threshold     : {}", ofi_threshold);
    println!("        Microprice Delta  : {:.2}", mp_delta_threshold);
    println!("        Max Position      : {} shares", max_pos);
    println!("        Order Shares      : {} shares", order_shares);

    println!("  [2/4] Memory-mapping tape and initializing simulation state...");
    // SAFETY: The file descriptor is valid and remains open for the lifetime of mmap.
    let mmap = unsafe {
        match MmapOptions::new().map(&file) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("[error] mmap failed: {}", e);
                process::exit(2);
            }
        }
    };

    #[cfg(target_os = "linux")]
    // SAFETY: Pointer and length originate directly from valid Mmap instance.
    unsafe {
        libc::madvise(
            mmap.as_ptr() as *mut libc::c_void,
            mmap.len(),
            libc::MADV_SEQUENTIAL | libc::MADV_WILLNEED,
        );
    }

    let config = DemConfig {
        ofi_threshold,
        microprice_delta_threshold: mp_delta_threshold,
        inventory_dampening_factor: 1.5,
        max_position: max_pos,
        default_order_shares: order_shares,
        max_order_shares: order_shares * 5,
        max_collar_bps: 100,
        firm_id: *b"DEM1",
        time_in_force: 0,
        _pad: [0; 16],
    };

    let mut locate_states: Vec<LocateState> = vec![LocateState::default(); MAX_LOCATES];
    let mut lobs: Vec<Option<LimitOrderBook>> = (0..MAX_LOCATES).map(|_| None).collect();
    let mut sim_orders: Vec<SimulatedOrder> = vec![SimulatedOrder::default(); MAX_LOCATES * 2];
    let mut accounting: Vec<LocateAccounting> = (0..MAX_LOCATES).map(|_| LocateAccounting::default()).collect();

    let mut market_event = MarketEvent::default();
    let mut fills: Vec<TradeFill> = Vec::with_capacity(1_000_000);

    let mmap_slice = &mmap[..];
    let total_bytes = mmap_slice.len();
    let mut pos = 0;
    let mut msg_count: u64 = 0;
    let mut total_signals: u64 = 0;
    let mut total_placed_orders: u64 = 0;
    let mut total_cancels: u64 = 0;

    println!("  [3/4] Running simulation and queue matching across ITCH tape...");
    let sim_start = Instant::now();

    while pos + 2 <= total_bytes {
        if max_msgs > 0 && msg_count >= max_msgs {
            break;
        }
        let msg_len = u16::from_be_bytes([mmap_slice[pos], mmap_slice[pos + 1]]) as usize;
        if msg_len == 0 || msg_len > 200 {
            pos += 1;
            continue;
        }
        let total = 2 + msg_len;
        if pos + total > total_bytes {
            break;
        }
        let msg_buf = &mmap_slice[pos + 2..pos + total];
        pos += total;
        msg_count += 1;

        if !parse_itch_message(msg_buf, &mut market_event) {
            continue;
        }

        let loc = market_event.stock_locate as usize;
        if loc >= MAX_LOCATES {
            continue;
        }
        if let Some(tl) = target_locate {
            if market_event.stock_locate != tl {
                continue;
            }
        }

        match market_event.kind {
            EventKind::AddOrder
            | EventKind::AddOrderMpid
            | EventKind::OrderExecuted
            | EventKind::OrderExecutedWithPrice
            | EventKind::OrderCancel
            | EventKind::OrderDelete
            | EventKind::OrderReplace => {}
            _ => continue,
        }

        if lobs[loc].is_none() {
            lobs[loc] = Some(LimitOrderBook::new(market_event.symbol));
            locate_states[loc].symbol = market_event.symbol;
            accounting[loc].symbol = market_event.symbol;
        }

        let lob = lobs[loc].as_mut().unwrap();

        let (affected_price, affected_side, effective_shares, is_execution) = match market_event.kind {
            EventKind::OrderExecuted | EventKind::OrderExecutedWithPrice => {
                if let Some((p, _s, side)) = lob.order_info(market_event.order_id) {
                    (p, side, market_event.shares as u64, true)
                } else {
                    (0, Side::Buy, 0, false)
                }
            }
            EventKind::OrderCancel => {
                if let Some((p, _s, side)) = lob.order_info(market_event.order_id) {
                    (p, side, market_event.shares as u64, false)
                } else {
                    (0, Side::Buy, 0, false)
                }
            }
            EventKind::OrderDelete => {
                if let Some((p, s, side)) = lob.order_info(market_event.order_id) {
                    (p, side, s as u64, false)
                } else {
                    (0, Side::Buy, 0, false)
                }
            }
            _ => (0, Side::Buy, 0, false),
        };

        if effective_shares > 0 {
            let slot_offset = match affected_side {
                Side::Buy => loc * 2,
                Side::Sell => loc * 2 + 1,
            };
            let order = &mut sim_orders[slot_offset];
            if order.active && order.remaining > 0 && order.price == affected_price {
                if market_event.timestamp_ns >= order.live_time_ns {
                    let mut available = effective_shares;
                    if order.ahead_volume > 0 {
                        let dec = available.min(order.ahead_volume);
                        order.ahead_volume -= dec;
                        available -= dec;
                    }
                    if order.ahead_volume == 0 && available > 0 && is_execution {
                        let fill_qty = (available as u32).min(order.remaining);
                        if fill_qty > 0 {
                            order.remaining -= fill_qty;
                            let fill_price_f64 = order.price as f64 / 10000.0;
                            let acc = &mut accounting[loc];
                            acc.total_volume += fill_qty as u64;

                            let mut trade_pnl = 0.0;
                            match order.side {
                                Side::Buy => {
                                    acc.cash -= fill_price_f64 * fill_qty as f64;
                                    if acc.position < 0 {
                                        let closing_qty = ((-acc.position) as u32).min(fill_qty);
                                        let pnl = (acc.avg_entry_price - fill_price_f64) * closing_qty as f64;
                                        acc.realized_pnl += pnl;
                                        trade_pnl = pnl;
                                        acc.total_trades += 1;
                                        if pnl > 0.0 {
                                            acc.winning_trades += 1;
                                        } else if pnl < 0.0 {
                                            acc.losing_trades += 1;
                                        }
                                    }
                                    let new_pos = acc.position + fill_qty as i32;
                                    if new_pos > 0 && acc.position >= 0 {
                                        let prev_cost = acc.avg_entry_price * acc.position as f64;
                                        let add_cost = fill_price_f64 * fill_qty as f64;
                                        acc.avg_entry_price = (prev_cost + add_cost) / new_pos as f64;
                                    } else if new_pos > 0 && acc.position < 0 {
                                        acc.avg_entry_price = fill_price_f64;
                                    }
                                    acc.position = new_pos;
                                }
                                Side::Sell => {
                                    acc.cash += fill_price_f64 * fill_qty as f64;
                                    if acc.position > 0 {
                                        let closing_qty = (acc.position as u32).min(fill_qty);
                                        let pnl = (fill_price_f64 - acc.avg_entry_price) * closing_qty as f64;
                                        acc.realized_pnl += pnl;
                                        trade_pnl = pnl;
                                        acc.total_trades += 1;
                                        if pnl > 0.0 {
                                            acc.winning_trades += 1;
                                        } else if pnl < 0.0 {
                                            acc.losing_trades += 1;
                                        }
                                    }
                                    let new_pos = acc.position - fill_qty as i32;
                                    if new_pos < 0 && acc.position <= 0 {
                                        let prev_cost = acc.avg_entry_price * (-acc.position) as f64;
                                        let add_cost = fill_price_f64 * fill_qty as f64;
                                        acc.avg_entry_price = (prev_cost + add_cost) / (-new_pos) as f64;
                                    } else if new_pos < 0 && acc.position > 0 {
                                        acc.avg_entry_price = fill_price_f64;
                                    }
                                    acc.position = new_pos;
                                }
                            }

                            let state = &mut locate_states[loc];
                            match order.side {
                                Side::Buy => {
                                    state.position = state.position.saturating_add(fill_qty as i32);
                                    if state.active_bid_shares <= fill_qty {
                                        state.active_bid_token = 0;
                                        state.active_bid_price = 0;
                                        state.active_bid_shares = 0;
                                    } else {
                                        state.active_bid_shares -= fill_qty;
                                    }
                                }
                                Side::Sell => {
                                    state.position = state.position.saturating_sub(fill_qty as i32);
                                    if state.active_ask_shares <= fill_qty {
                                        state.active_ask_token = 0;
                                        state.active_ask_price = 0;
                                        state.active_ask_shares = 0;
                                    } else {
                                        state.active_ask_shares -= fill_qty;
                                    }
                                }
                            }

                            fills.push(TradeFill {
                                timestamp_ns: market_event.timestamp_ns,
                                locate: loc as u16,
                                side: order.side,
                                price: order.price,
                                shares: fill_qty,
                                pnl_delta: trade_pnl,
                            });

                            if order.remaining == 0 {
                                order.active = false;
                            }
                        }
                    }
                }
            }
        }

        lob.apply_event(&market_event);
        let bbo = lob.bbo();

        let state = &mut locate_states[loc];
        state.prev_bid_p = state.best_bid_p;
        state.prev_bid_q = state.best_bid_q;
        state.prev_ask_p = state.best_ask_p;
        state.prev_ask_q = state.best_ask_q;
        state.best_bid_p = bbo.bid_price;
        state.best_bid_q = bbo.bid_shares;
        state.best_ask_p = bbo.ask_price;
        state.best_ask_q = bbo.ask_shares;

        if bbo.bid_price > 0 && bbo.ask_price < u32::MAX {
            accounting[loc].last_mid = (bbo.bid_price as f64 + bbo.ask_price as f64) * 0.5 / 10000.0;
        }

        let decision = evaluate_alpha(state, &config, loc as u16);
        if decision.action != SignalAction::None {
            total_signals += 1;
            match decision.action {
                SignalAction::EnterBuy => {
                    let ahead = lob.shares_at_price(decision.price, Side::Buy);
                    let slot = loc * 2;
                    sim_orders[slot] = SimulatedOrder {
                        order_token: decision.order_token,
                        locate: loc as u16,
                        price: decision.price,
                        shares: decision.shares,
                        remaining: decision.shares,
                        side: Side::Buy,
                        live_time_ns: market_event.timestamp_ns + transit_latency_ns,
                        ahead_volume: ahead,
                        active: true,
                    };
                    total_placed_orders += 1;
                }
                SignalAction::EnterSell => {
                    let ahead = lob.shares_at_price(decision.price, Side::Sell);
                    let slot = loc * 2 + 1;
                    sim_orders[slot] = SimulatedOrder {
                        order_token: decision.order_token,
                        locate: loc as u16,
                        price: decision.price,
                        shares: decision.shares,
                        remaining: decision.shares,
                        side: Side::Sell,
                        live_time_ns: market_event.timestamp_ns + transit_latency_ns,
                        ahead_volume: ahead,
                        active: true,
                    };
                    total_placed_orders += 1;
                }
                SignalAction::CancelBid => {
                    let slot = loc * 2;
                    if sim_orders[slot].active {
                        sim_orders[slot].active = false;
                        total_cancels += 1;
                    }
                }
                SignalAction::CancelAsk => {
                    let slot = loc * 2 + 1;
                    if sim_orders[slot].active {
                        sim_orders[slot].active = false;
                        total_cancels += 1;
                    }
                }
                SignalAction::None => {}
            }
        }
    }

    let sim_duration = sim_start.elapsed();
    let secs = sim_duration.as_secs_f64();

    println!("  [4/4] Computing full mark-to-market PnL and trade statistics...");

    let mut total_realized_pnl = 0.0;
    let mut total_unrealized_pnl = 0.0;
    let mut total_volume = 0u64;
    let mut total_roundtrips = 0u64;
    let mut total_wins = 0u64;
    let mut total_losses = 0u64;

    let mut active_symbols: Vec<(u16, String, f64, f64, f64, i32, u64, u64, f64)> = Vec::new();

    for loc in 0..MAX_LOCATES {
        let acc = &accounting[loc];
        if acc.total_volume == 0 && acc.position == 0 {
            continue;
        }
        let unrealized = if acc.position != 0 && acc.last_mid > 0.0 {
            acc.position as f64 * (acc.last_mid - acc.avg_entry_price)
        } else {
            0.0
        };
        let gross_pnl = acc.realized_pnl + unrealized;

        total_realized_pnl += acc.realized_pnl;
        total_unrealized_pnl += unrealized;
        total_volume += acc.total_volume;
        total_roundtrips += acc.total_trades;
        total_wins += acc.winning_trades;
        total_losses += acc.losing_trades;

        let win_rate = if acc.total_trades > 0 {
            (acc.winning_trades as f64 / acc.total_trades as f64) * 100.0
        } else {
            0.0
        };

        active_symbols.push((
            loc as u16,
            symbol_to_string(&acc.symbol),
            acc.realized_pnl,
            unrealized,
            gross_pnl,
            acc.position,
            acc.total_volume,
            acc.total_trades,
            win_rate,
        ));
    }

    active_symbols.sort_by(|a, b| b.4.partial_cmp(&a.4).unwrap_or(std::cmp::Ordering::Equal));

    let total_gross_pnl = total_realized_pnl + total_unrealized_pnl;
    let overall_win_rate = if total_roundtrips > 0 {
        (total_wins as f64 / total_roundtrips as f64) * 100.0
    } else {
        0.0
    };

    println!();
    println!("  +=============================================================================+");
    println!("  |                       B A C K T E S T   R E S U L T S                       |");
    println!("  +=============================================================================+");
    println!("  Replay Duration     : {:.3} s", secs);
    println!("  Total Messages      : {}", msg_count);
    println!("  Alpha Signals       : {}", total_signals);
    println!("  Orders Placed       : {}", total_placed_orders);
    println!("  Orders Cancelled    : {}", total_cancels);
    println!("  Total Fills         : {}", fills.len());
    println!("  Total Shares Traded : {}", total_volume);
    println!();
    println!("  +--------------------------- PnL & PERFORMANCE -------------------------------+");
    println!("  Realized PnL        : ${:>12.2}", total_realized_pnl);
    println!("  Unrealized PnL      : ${:>12.2}", total_unrealized_pnl);
    println!("  Gross Total PnL     : ${:>12.2}", total_gross_pnl);
    println!("  Total Roundtrips    : {:>12}", total_roundtrips);
    println!("  Winning Trades      : {:>12}", total_wins);
    println!("  Losing Trades       : {:>12}", total_losses);
    println!("  Win Rate            : {:>11.2}%", overall_win_rate);
    println!();

    println!("  +--------------------------- TOP SYMBOL BREAKDOWN ----------------------------+");
    println!("  {:<6} {:<8} {:>12} {:>12} {:>12} {:>8} {:>10} {:>8}",
        "LOCATE", "SYMBOL", "REALIZED", "UNREALIZED", "GROSS PnL", "POS", "VOLUME", "WIN %");
    println!("  {}", "-".repeat(82));

    for item in active_symbols.iter().take(20) {
        println!("  {:<6} {:<8} ${:>11.2} ${:>11.2} ${:>11.2} {:>8} {:>10} {:>7.1}%",
            item.0, item.1, item.2, item.3, item.4, item.5, item.6, item.8);
    }
    println!("  +=============================================================================+");
    println!();
}
