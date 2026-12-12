use aw_core::profile::probes::rdtsc;
use aw_exchange::itch::parse_itch_message;
use aw_exchange::lob::LimitOrderBook;
use aw_exchange::order::{EventKind, MarketEvent};
use aw_exchange::ouch::{SIDE_BUY, SIDE_SELL};
use aw_exchange::session::{OrderTracker, SessionState, SoupSessionManager};
use aw_exchange::soupbintcp::{SoupFramer, SoupInbound};
use aw_net::driver::{LiveNetworkEndpoint, LowLatencySocketConfig};
use dem_core::alpha::evaluate_alpha;
use dem_core::ouch_simd::{format_cancel_order_simd, format_enter_order_simd, format_order_token};
use dem_core::types::{DemConfig, LocateState, SignalAction, MAX_LOCATES};
use std::env;

const MAX_ORDERS: usize = 65536;
const FRAMER_BUF_SIZE: usize = 128 * 1024;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("Usage: dem_live <host:port> <token_prefix>");
        return;
    }

    let host_port = &args[1];
    let token_prefix: u64 = args[2].parse().unwrap_or(1);

    println!("=== DEM (Deus Ex Machina) Live Trading Engine ===");
    println!("Connecting to NASDAQ Gateway: {}", host_port);

    let config = DemConfig::default();
    let mut locate_states: Vec<LocateState> = (0..MAX_LOCATES).map(|_| LocateState::default()).collect();
    let mut lobs: Vec<Option<LimitOrderBook>> = (0..MAX_LOCATES).map(|_| None).collect();
    let mut order_tracker = OrderTracker::<MAX_ORDERS>::new(token_prefix);

    let mut session = SoupSessionManager::new(
        b"DEMUSR",
        b"DEMPASS123",
        b"SESSION001",
        2_700_000_000,
    );

    let sock_config = LowLatencySocketConfig::default();
    let mut endpoint = match LiveNetworkEndpoint::connect(host_port, &sock_config) {
        Ok(ep) => ep,
        Err(e) => {
            eprintln!("Failed to connect to gateway: {:?}", e);
            return;
        }
    };

    println!("TCP link established with SO_BUSY_POLL, TCP_NODELAY, and TCP_QUICKACK");

    let mut login_buf = [0u8; 49];
    let login_len = session.build_login_frame(&mut login_buf, rdtsc());
    let _ = endpoint.write_direct(&login_buf[..login_len]);
    let _ = endpoint.flush_direct();

    let mut framer = SoupFramer::new(FRAMER_BUF_SIZE);
    let mut ouch_out = [0u8; 64];
    let mut token_buf = [0u8; 14];
    let mut hb_buf = [0u8; 3];
    let mut event = MarketEvent::default();

    let mut total_itch_msgs: u64 = 0;
    let mut total_orders_dispatched: u64 = 0;

    println!("Entering zero-allocation sub-microsecond polling loop...");

    loop {
        let now_tsc = rdtsc();

        if let Some(hb_len) = session.build_heartbeat_if_due(&mut hb_buf, now_tsc) {
            let _ = endpoint.write_direct(&hb_buf[..hb_len]);
        }

        let write_buf = framer.write_buf();
        match endpoint.read_direct(write_buf) {
            Ok(0) => {}
            Ok(n) => {
                framer.advance_write(n);
                while let Some((packet, _consumed)) = framer.next_message() {
                    match packet {
                        SoupInbound::LoginAccepted { session: sess_id, sequence_number: _ } => {
                            session.on_login_accepted(&sess_id, 1, now_tsc);
                            println!("SoupBinTCP Login Accepted. Session: {:?}", sess_id);
                        }
                        SoupInbound::LoginRejected { reject_code } => {
                            session.on_login_rejected(reject_code);
                            eprintln!("Login Rejected: code {}", reject_code);
                            return;
                        }
                        SoupInbound::SequencedData { payload } => {
                            session.on_sequenced_packet(now_tsc);
                            total_itch_msgs += 1;

                            if parse_itch_message(payload, &mut event) {
                                let locate = event.stock_locate as usize;

                                if locate < MAX_LOCATES {
                                    match event.kind {
                                        EventKind::AddOrder
                                        | EventKind::AddOrderMpid
                                        | EventKind::OrderExecuted
                                        | EventKind::OrderExecutedWithPrice
                                        | EventKind::OrderCancel
                                        | EventKind::OrderDelete
                                        | EventKind::OrderReplace => {
                                            if lobs[locate].is_none() {
                                                lobs[locate] = Some(LimitOrderBook::new(event.symbol));
                                                locate_states[locate].symbol = event.symbol;
                                            }

                                            let lob = lobs[locate].as_mut().unwrap();
                                            lob.apply_event(&event);
                                            let bbo = lob.bbo();

                                            let state = &mut locate_states[locate];
                                            state.prev_bid_p = state.best_bid_p;
                                            state.prev_bid_q = state.best_bid_q;
                                            state.prev_ask_p = state.best_ask_p;
                                            state.prev_ask_q = state.best_ask_q;

                                            state.best_bid_p = bbo.bid_price;
                                            state.best_bid_q = bbo.bid_shares;
                                            state.best_ask_p = bbo.ask_price;
                                            state.best_ask_q = bbo.ask_shares;

                                            let decision = evaluate_alpha(state, &config, locate as u16);

                                            match decision.action {
                                                SignalAction::EnterBuy => {
                                                    format_order_token(decision.order_token, &mut token_buf);
                                                    let len = format_enter_order_simd(
                                                        &token_buf,
                                                        SIDE_BUY,
                                                        decision.shares,
                                                        &state.symbol,
                                                        decision.price,
                                                        config.time_in_force,
                                                        &config.firm_id,
                                                        &mut ouch_out,
                                                    );
                                                    let _ = endpoint.write_direct(&ouch_out[..len]);
                                                    order_tracker.register_outbound_order(
                                                        decision.order_token,
                                                        locate as u16,
                                                        SIDE_BUY,
                                                        decision.price,
                                                        decision.shares,
                                                        now_tsc,
                                                    );
                                                    total_orders_dispatched += 1;
                                                }
                                                SignalAction::EnterSell => {
                                                    format_order_token(decision.order_token, &mut token_buf);
                                                    let len = format_enter_order_simd(
                                                        &token_buf,
                                                        SIDE_SELL,
                                                        decision.shares,
                                                        &state.symbol,
                                                        decision.price,
                                                        config.time_in_force,
                                                        &config.firm_id,
                                                        &mut ouch_out,
                                                    );
                                                    let _ = endpoint.write_direct(&ouch_out[..len]);
                                                    order_tracker.register_outbound_order(
                                                        decision.order_token,
                                                        locate as u16,
                                                        SIDE_SELL,
                                                        decision.price,
                                                        decision.shares,
                                                        now_tsc,
                                                    );
                                                    total_orders_dispatched += 1;
                                                }
                                                SignalAction::CancelBid | SignalAction::CancelAsk => {
                                                    format_order_token(decision.order_token, &mut token_buf);
                                                    let len = format_cancel_order_simd(
                                                        &token_buf,
                                                        decision.shares,
                                                        &mut ouch_out,
                                                    );
                                                    let _ = endpoint.write_direct(&ouch_out[..len]);
                                                    order_tracker.on_order_canceled(decision.order_token);
                                                    total_orders_dispatched += 1;
                                                }
                                                SignalAction::None => {}
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        SoupInbound::ServerHeartbeat => {}
                        SoupInbound::EndOfSession => {
                            println!("Exchange EndOfSession signal received.");
                            return;
                        }
                        SoupInbound::UnsequencedData { .. } => {}
                        SoupInbound::Debug { .. } => {}
                        SoupInbound::Unknown { .. } => {}
                    }
                }
                framer.compact();
            }
            Err(e) => {
                eprintln!("Socket read error: {:?}", e);
                break;
            }
        }

        if session.state == SessionState::Terminated {
            break;
        }
    }

    println!("Engine stopped. Total ITCH messages: {}, Total orders: {}", total_itch_msgs, total_orders_dispatched);
}
