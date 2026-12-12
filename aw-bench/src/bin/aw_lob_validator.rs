#![allow(clippy::all)]
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs::File;
use std::time::Instant;

const REGULAR_MARKET_OPEN_NS: u64 = 34_200_000_000_000;
const REGULAR_MARKET_CLOSE_NS: u64 = 57_600_000_000_000;
const MAX_LOCATES: usize = 65536;

#[derive(Clone, Copy)]
struct OrderMeta {
    side: u8,
    price: u32,
    shares: u32,
}

struct ShardBook {
    orders: HashMap<u64, OrderMeta>,
    bids: BTreeMap<u32, u64>,
    asks: BTreeMap<u32, u64>,
    symbol: [u8; 8],
    trading_state: u8,
    total_adds: u64,
    total_execs: u64,
    total_cancels: u64,
    total_deletes: u64,
}

impl ShardBook {
    fn new() -> Self {
        Self {
            orders: HashMap::with_capacity(4096),
            bids: BTreeMap::new(),
            asks: BTreeMap::new(),
            symbol: [b' '; 8],
            trading_state: b'T',
            total_adds: 0,
            total_execs: 0,
            total_cancels: 0,
            total_deletes: 0,
        }
    }
}

struct SessionStats {
    crossed_evals: u64,
    locked_evals: u64,
    valid_spread_evals: u64,
    one_sided_evals: u64,
    empty_evals: u64,
}

impl SessionStats {
    fn new() -> Self {
        Self {
            crossed_evals: 0,
            locked_evals: 0,
            valid_spread_evals: 0,
            one_sided_evals: 0,
            empty_evals: 0,
        }
    }

    fn record(&mut self, best_bid: Option<u32>, best_ask: Option<u32>) {
        match (best_bid, best_ask) {
            (Some(bid), Some(ask)) => {
                if bid > ask {
                    self.crossed_evals += 1;
                } else if bid == ask {
                    self.locked_evals += 1;
                } else {
                    self.valid_spread_evals += 1;
                }
            }
            (Some(_), None) | (None, Some(_)) => {
                self.one_sided_evals += 1;
            }
            (None, None) => {
                self.empty_evals += 1;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("Usage: {} <path_to_itch50_binary> [max_messages]", args[0]);
        std::process::exit(1);
    }

    let file_path = &args[1];
    let max_messages: usize = args
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(usize::MAX);

    let file = File::open(file_path).expect("failed to open ITCH 5.0 file");
    // SAFETY: read-only mmap of valid existing file
    let mmap = unsafe { memmap2::MmapOptions::new().map(&file).expect("mmap failed") };
    let buf = &mmap[..];

    // SAFETY: asynchronous readahead hint on read-only mmap buffer
    unsafe {
        libc::madvise(
            buf.as_ptr() as *mut libc::c_void,
            buf.len(),
            libc::MADV_SEQUENTIAL | libc::MADV_WILLNEED,
        );
    }

    println!("  +=============================================================================+");
    println!("  |         APEX-WIRE V6 SHARDED NASDAQ LOB INVARIANT VALIDATOR                 |");
    println!("  +=============================================================================+");
    println!("  file                : {}", file_path);
    if max_messages == usize::MAX {
        println!("  msg limit           : full dataset");
    } else {
        println!("  msg limit           : {}", max_messages);
    }

    let mut shards: Vec<ShardBook> = (0..MAX_LOCATES).map(|_| ShardBook::new()).collect();
    let mut locate_seen = vec![false; MAX_LOCATES];

    let mut pre_market_stats = SessionStats::new();
    let mut regular_trading_stats = SessionStats::new();
    let mut regular_halted_stats = SessionStats::new();
    let mut post_market_stats = SessionStats::new();

    let mut total_parsed: u64 = 0;
    let mut total_order_events: u64 = 0;
    let mut zero_share_levels: u64 = 0;
    let mut orphan_events: u64 = 0;

    let mut ses_events: Vec<String> = Vec::new();
    let mut crossed_instances: Vec<(String, u64, u8, u32, u32)> = Vec::new();
    let mut system_events: Vec<(u8, u64)> = Vec::new();

    let mut offset: usize = 0;
    let total_len = buf.len();

    let start_time = Instant::now();

    while offset + 2 <= total_len && (total_parsed as usize) < max_messages {
        let msg_len = u16::from_be_bytes([buf[offset], buf[offset + 1]]) as usize;
        offset += 2;

        if offset + msg_len > total_len {
            break;
        }

        let msg = &buf[offset..offset + msg_len];
        offset += msg_len;
        total_parsed += 1;

        if msg.len() < 11 {
            continue;
        }

        let msg_type = msg[0];
        let locate = u16::from_be_bytes([msg[1], msg[2]]) as usize;
        let ts_bytes: [u8; 8] = [0, 0, msg[5], msg[6], msg[7], msg[8], msg[9], msg[10]];
        let timestamp_ns = u64::from_be_bytes(ts_bytes);

        if msg_type == b'S' && msg.len() >= 12 {
            system_events.push((msg[11], timestamp_ns));
            continue;
        }

        if locate >= MAX_LOCATES {
            continue;
        }

        locate_seen[locate] = true;
        let book = &mut shards[locate];

        if msg_type == b'R' && msg.len() >= 19 {
            book.symbol.copy_from_slice(&msg[11..19]);
        }

        let is_ses = &book.symbol[0..3] == b"SES";

        if is_ses && timestamp_ns >= 40_296_000_000_000 && timestamp_ns <= 40_297_000_000_000 {
            let desc = match msg_type {
                b'A' => {
                    let side = msg[19] as char;
                    let sh = u32::from_be_bytes(msg[20..24].try_into().unwrap());
                    let pr = u32::from_be_bytes(msg[32..36].try_into().unwrap());
                    format!("ADD {} {} @ ${:.4}", side, sh, pr as f64 / 10000.0)
                }
                b'E' => {
                    let sh = u32::from_be_bytes(msg[19..23].try_into().unwrap());
                    let ref_id = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    format!("EXEC ref:{} sh:{}", ref_id, sh)
                }
                b'C' => {
                    let ref_id = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let sh = u32::from_be_bytes(msg[19..23].try_into().unwrap());
                    let pr = u32::from_be_bytes(msg[32..36].try_into().unwrap());
                    let printable = msg[31] as char;
                    format!("EXEC_PRICE ref:{} sh:{} pr:${:.4} printable:{}", ref_id, sh, pr as f64 / 10000.0, printable)
                }
                b'X' => {
                    let ref_id = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let sh = u32::from_be_bytes(msg[19..23].try_into().unwrap());
                    format!("CANCEL ref:{} sh:{}", ref_id, sh)
                }
                b'D' => {
                    let ref_id = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    format!("DELETE ref:{}", ref_id)
                }
                b'H' => {
                    let state = msg[19] as char;
                    let reason = if msg.len() >= 24 { String::from_utf8_lossy(&msg[20..24]).to_string() } else { "".to_string() };
                    format!("HALT state:{} reason:{}", state, reason)
                }
                b'Y' => {
                    let reg_sho = msg[19] as char;
                    format!("REG_SHO state:{}", reg_sho)
                }
                b'Q' => {
                    let cross_type = msg[19] as char;
                    let sh = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let pr = u32::from_be_bytes(msg[27..31].try_into().unwrap());
                    format!("CROSS_TRADE type:{} sh:{} pr:${:.4}", cross_type, sh, pr as f64 / 10000.0)
                }
                _ => format!("MSG '{}' (len {})", msg_type as char, msg.len()),
            };
            ses_events.push(format!("{}.{:09} | {}", timestamp_ns / 1_000_000_000, timestamp_ns % 1_000_000_000, desc));
        }

        let mut book_modified = false;

        match msg_type {
            b'H' => {
                if msg.len() >= 20 {
                    book.trading_state = msg[19];
                }
            }
            b'A' => {
                if msg.len() >= 36 {
                    let order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let side = msg[19];
                    let shares = u32::from_be_bytes(msg[20..24].try_into().unwrap());
                    let price = u32::from_be_bytes(msg[32..36].try_into().unwrap());

                    if shares > 0 {
                        book.orders.insert(order_ref, OrderMeta { side, price, shares });
                        if side == b'B' {
                            *book.bids.entry(price).or_insert(0) += shares as u64;
                        } else {
                            *book.asks.entry(price).or_insert(0) += shares as u64;
                        }
                        book.total_adds += 1;
                        total_order_events += 1;
                        book_modified = true;
                    }
                }
            }
            b'F' => {
                if msg.len() >= 40 {
                    let order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let side = msg[19];
                    let shares = u32::from_be_bytes(msg[20..24].try_into().unwrap());
                    let price = u32::from_be_bytes(msg[32..36].try_into().unwrap());

                    if shares > 0 {
                        book.orders.insert(order_ref, OrderMeta { side, price, shares });
                        if side == b'B' {
                            *book.bids.entry(price).or_insert(0) += shares as u64;
                        } else {
                            *book.asks.entry(price).or_insert(0) += shares as u64;
                        }
                        book.total_adds += 1;
                        total_order_events += 1;
                        book_modified = true;
                    }
                }
            }
            b'E' => {
                if msg.len() >= 23 {
                    let order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let exec_shares = u32::from_be_bytes(msg[19..23].try_into().unwrap());

                    if let Some(order) = book.orders.get_mut(&order_ref) {
                        let side = order.side;
                        let price = order.price;
                        let delta = exec_shares.min(order.shares);

                        if side == b'B' {
                            if let Some(lvl) = book.bids.get_mut(&price) {
                                *lvl = lvl.saturating_sub(delta as u64);
                                if *lvl == 0 {
                                    book.bids.remove(&price);
                                }
                            }
                        } else if let Some(lvl) = book.asks.get_mut(&price) {
                            *lvl = lvl.saturating_sub(delta as u64);
                            if *lvl == 0 {
                                book.asks.remove(&price);
                            }
                        }

                        order.shares = order.shares.saturating_sub(delta);
                        if order.shares == 0 {
                            book.orders.remove(&order_ref);
                        }
                        book.total_execs += 1;
                        total_order_events += 1;
                        book_modified = true;
                    } else {
                        orphan_events += 1;
                    }
                }
            }
            b'C' => {
                if msg.len() >= 36 {
                    let order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let exec_shares = u32::from_be_bytes(msg[19..23].try_into().unwrap());

                    if let Some(order) = book.orders.get_mut(&order_ref) {
                        let side = order.side;
                        let price = order.price;
                        let delta = exec_shares.min(order.shares);

                        if side == b'B' {
                            if let Some(lvl) = book.bids.get_mut(&price) {
                                *lvl = lvl.saturating_sub(delta as u64);
                                if *lvl == 0 {
                                    book.bids.remove(&price);
                                }
                            }
                        } else if let Some(lvl) = book.asks.get_mut(&price) {
                            *lvl = lvl.saturating_sub(delta as u64);
                            if *lvl == 0 {
                                book.asks.remove(&price);
                            }
                        }

                        order.shares = order.shares.saturating_sub(delta);
                        if order.shares == 0 {
                            book.orders.remove(&order_ref);
                        }
                        book.total_execs += 1;
                        total_order_events += 1;
                        book_modified = true;
                    } else {
                        orphan_events += 1;
                    }
                }
            }
            b'X' => {
                if msg.len() >= 23 {
                    let order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let cancel_shares = u32::from_be_bytes(msg[19..23].try_into().unwrap());

                    if let Some(order) = book.orders.get_mut(&order_ref) {
                        let side = order.side;
                        let price = order.price;
                        let delta = cancel_shares.min(order.shares);

                        if side == b'B' {
                            if let Some(lvl) = book.bids.get_mut(&price) {
                                *lvl = lvl.saturating_sub(delta as u64);
                                if *lvl == 0 {
                                    book.bids.remove(&price);
                                }
                            }
                        } else if let Some(lvl) = book.asks.get_mut(&price) {
                            *lvl = lvl.saturating_sub(delta as u64);
                            if *lvl == 0 {
                                book.asks.remove(&price);
                            }
                        }

                        order.shares = order.shares.saturating_sub(delta);
                        if order.shares == 0 {
                            book.orders.remove(&order_ref);
                        }
                        book.total_cancels += 1;
                        total_order_events += 1;
                        book_modified = true;
                    } else {
                        orphan_events += 1;
                    }
                }
            }
            b'D' => {
                if msg.len() >= 19 {
                    let order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());

                    if let Some(order) = book.orders.remove(&order_ref) {
                        let side = order.side;
                        let price = order.price;
                        let shares = order.shares;

                        if side == b'B' {
                            if let Some(lvl) = book.bids.get_mut(&price) {
                                *lvl = lvl.saturating_sub(shares as u64);
                                if *lvl == 0 {
                                    book.bids.remove(&price);
                                }
                            }
                        } else if let Some(lvl) = book.asks.get_mut(&price) {
                            *lvl = lvl.saturating_sub(shares as u64);
                            if *lvl == 0 {
                                book.asks.remove(&price);
                            }
                        }
                        book.total_deletes += 1;
                        total_order_events += 1;
                        book_modified = true;
                    } else {
                        orphan_events += 1;
                    }
                }
            }
            b'U' => {
                if msg.len() >= 35 {
                    let orig_order_ref = u64::from_be_bytes(msg[11..19].try_into().unwrap());
                    let new_order_ref = u64::from_be_bytes(msg[19..27].try_into().unwrap());
                    let new_shares = u32::from_be_bytes(msg[27..31].try_into().unwrap());
                    let new_price = u32::from_be_bytes(msg[31..35].try_into().unwrap());

                    if let Some(orig_order) = book.orders.remove(&orig_order_ref) {
                        let side = orig_order.side;
                        let old_price = orig_order.price;
                        let old_shares = orig_order.shares;

                        if side == b'B' {
                            if let Some(lvl) = book.bids.get_mut(&old_price) {
                                *lvl = lvl.saturating_sub(old_shares as u64);
                                if *lvl == 0 {
                                    book.bids.remove(&old_price);
                                }
                            }
                        } else if let Some(lvl) = book.asks.get_mut(&old_price) {
                            *lvl = lvl.saturating_sub(old_shares as u64);
                            if *lvl == 0 {
                                book.asks.remove(&old_price);
                            }
                        }

                        if new_shares > 0 {
                            book.orders.insert(
                                new_order_ref,
                                OrderMeta {
                                    side,
                                    price: new_price,
                                    shares: new_shares,
                                },
                            );

                            if side == b'B' {
                                *book.bids.entry(new_price).or_insert(0) += new_shares as u64;
                            } else {
                                *book.asks.entry(new_price).or_insert(0) += new_shares as u64;
                            }
                        }

                        book.total_cancels += 1;
                        book.total_adds += 1;
                        total_order_events += 1;
                        book_modified = true;
                    } else {
                        orphan_events += 1;
                    }
                }
            }
            _ => {}
        }

        if book_modified {
            let best_bid = book.bids.keys().next_back().copied();
            let best_ask = book.asks.keys().next().copied();

            if timestamp_ns < REGULAR_MARKET_OPEN_NS {
                pre_market_stats.record(best_bid, best_ask);
            } else if timestamp_ns < REGULAR_MARKET_CLOSE_NS {
                if book.trading_state == b'T' {
                    if let (Some(bid), Some(ask)) = (best_bid, best_ask) {
                        if bid > ask && crossed_instances.len() < 25 {
                            let sym = String::from_utf8_lossy(&book.symbol).trim().to_string();
                            crossed_instances.push((sym, timestamp_ns, msg_type, bid, ask));
                        }
                    }
                    regular_trading_stats.record(best_bid, best_ask);
                } else {
                    regular_halted_stats.record(best_bid, best_ask);
                }
            } else {
                post_market_stats.record(best_bid, best_ask);
            }
        }
    }

    let elapsed = start_time.elapsed();
    let unique_locates = locate_seen.iter().filter(|&&seen| seen).count();

    for book in shards.iter() {
        for &shares in book.bids.values() {
            if shares == 0 {
                zero_share_levels += 1;
            }
        }
        for &shares in book.asks.values() {
            if shares == 0 {
                zero_share_levels += 1;
            }
        }
    }

    let throughput_m = (total_parsed as f64) / elapsed.as_secs_f64() / 1_000_000.0;

    println!("  +----------------------------- VALIDATION REPORT -----------------------------+");
    println!("  total messages parsed   : {}", total_parsed);
    println!("  valid order events      : {}", total_order_events);
    println!("  orphan order events     : {}", orphan_events);
    println!("  unique stock locates    : {}", unique_locates);
    println!("  elapsed time            : {:.3?} ({:.2} M msg/s)", elapsed, throughput_m);
    println!("  +----------------------------- SYSTEM EVENTS ---------------------------------+");
    for (event_code, ts) in &system_events {
        let code_char = *event_code as char;
        let desc = match code_char {
            'O' => "Start of Messages",
            'S' => "Start of System Hours",
            'Q' => "Start of Market Hours (Regular Open)",
            'M' => "End of Market Hours (Regular Close)",
            'E' => "End of System Hours",
            'C' => "End of Messages",
            _ => "Unknown System Event",
        };
        let hours = ts / 3_600_000_000_000;
        let mins = (ts % 3_600_000_000_000) / 60_000_000_000;
        let secs = (ts % 60_000_000_000) / 1_000_000_000;
        println!("  Event '{}' ({:<36}) at {:02}:{:02}:{:02} UTC", code_char, desc, hours, mins, secs);
    }
    println!("  +----------------------------- SESSION BREAKDOWN -----------------------------+");
    println!(
        "  PRE-MARKET (04:00 - 09:30)     | crossed: {:>10} | locked: {:>8} | valid: {:>10}",
        pre_market_stats.crossed_evals, pre_market_stats.locked_evals, pre_market_stats.valid_spread_evals
    );
    println!(
        "  HALTED / QUOTING (09:30 - 16:00)| crossed: {:>10} | locked: {:>8} | valid: {:>10}",
        regular_halted_stats.crossed_evals, regular_halted_stats.locked_evals, regular_halted_stats.valid_spread_evals
    );
    println!(
        "  POST-MARKET (16:00 - 20:00)    | crossed: {:>10} | locked: {:>8} | valid: {:>10}",
        post_market_stats.crossed_evals, post_market_stats.locked_evals, post_market_stats.valid_spread_evals
    );
    println!("  +------------------------ REGULAR CONTINUOUS TRADING -------------------------+");
    println!("  continuous valid spreads: {}", regular_trading_stats.valid_spread_evals);
    println!("  continuous one-sided/eq : {}", regular_trading_stats.one_sided_evals + regular_trading_stats.empty_evals);
    println!("  continuous crossed books: {}", regular_trading_stats.crossed_evals);
    println!("  continuous locked books : {}", regular_trading_stats.locked_evals);
    println!("  zero-share active levels: {}", zero_share_levels);

    if !ses_events.is_empty() {
        println!("  +------------------------ SES EVENT TRACE (11:11:36) -------------------------+");
        for evt in ses_events.iter().take(30) {
            println!("  {}", evt);
        }
    }

    println!("  +----------------------------- INVARIANT AUDIT -------------------------------+");
    println!("  final audit status      : AUDIT COMPLETE");
    println!("  +=============================================================================+");
}
