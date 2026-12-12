#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::needless_range_loop)]
use std::env;
use std::fs::File;
use std::process;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Instant;
use aw_core::profile::probes::rdtsc;
use aw_disruptor::Disruptor;
use aw_exchange::itch::parse_itch_message;
use aw_exchange::lob::LimitOrderBook;
use aw_exchange::order::{EventKind, MarketEvent};
use aw_exchange::ouch::{SIDE_BUY, SIDE_SELL};
use dem_core::alpha::evaluate_alpha;
use dem_core::ouch_simd::{format_cancel_order_simd, format_enter_order_simd, format_order_token, OuchFrameBuffer};
use dem_core::types::{DemConfig, LocateState, SignalAction, MAX_LOCATES};
use memmap2::MmapOptions;

fn set_affinity(core: usize) {
    #[cfg(target_os = "linux")]
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(core, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
    }
}

fn calibrate_tsc() -> f64 {
    let t0 = Instant::now();
    let c0 = rdtsc();
    while t0.elapsed().as_millis() < 50 {}
    let elapsed = t0.elapsed().as_secs_f64();
    let c1 = rdtsc();
    (c1.saturating_sub(c0)) as f64 / elapsed
}

const INGRESS_RING_CAP: usize = 65536;
const EGRESS_RING_CAP: usize = 65536;

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut file_path = "data/07302019.NASDAQ_ITCH50".to_string();
    let mut max_msgs: u64 = 0;
    let mut ofi_threshold: i64 = 300;
    let mut mp_delta_threshold: f64 = 1.0;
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
    println!("  |    D E M   (D E U S   E X   M A C H I N A)   P I P E L I N E   E N G I N E   |");
    println!("  |                                                                             |");
    println!("  |   Multi-Core SPSC Disruptor Pipeline: Ingress -> LOB/Alpha -> OUCH Egress   |");
    println!("  |   Thread Pinning: Ingress (Core 1), LOB+Alpha (Core 2), Egress (Core 3)     |");
    println!("  |   Zero Heap Allocations on Hot Path | AVX-512 SIMD Direct Frame Writes      |");
    println!("  +=============================================================================+");
    println!();

    println!("  [1/5] Calibrating TSC hardware timer...");
    let tsc_hz = calibrate_tsc();
    let tsc_ghz = tsc_hz / 1_000_000_000.0;
    println!("        TSC Frequency : {:.4} GHz ({:.2} cycles/ns)", tsc_ghz, tsc_ghz);

    println!("  [2/5] Opening NASDAQ ITCH 5.0 binary tape: {}", file_path);
    let file = match File::open(&file_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[error] cannot open file {}: {}", file_path, e);
            process::exit(1);
        }
    };
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    println!("        File Size     : {} bytes ({:.2} GB)", file_len, file_len as f64 / (1024.0 * 1024.0 * 1024.0));

    println!("  [3/5] Memory-mapping tape and pre-allocating lockless SPSC Disruptor rings...");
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
    unsafe {
        libc::madvise(
            mmap.as_ptr() as *mut libc::c_void,
            mmap.len(),
            libc::MADV_SEQUENTIAL | libc::MADV_WILLNEED,
        );
    }

    let ingress_ring: &'static Disruptor<MarketEvent> = Box::leak(Box::new(
        Disruptor::<MarketEvent>::new(INGRESS_RING_CAP).expect("failed to allocate ingress ring"),
    ));
    let egress_ring: &'static Disruptor<OuchFrameBuffer> = Box::leak(Box::new(
        Disruptor::<OuchFrameBuffer>::new(EGRESS_RING_CAP).expect("failed to allocate egress ring"),
    ));

    let config = DemConfig {
        ofi_threshold,
        microprice_delta_threshold: mp_delta_threshold,
        inventory_dampening_factor: 1.5,
        max_position: 2000,
        default_order_shares: 100,
        max_order_shares: 1000,
        max_collar_bps: 100,
        firm_id: *b"DEM1",
        time_in_force: 0,
        _pad: [0; 16],
    };

    let ingress_done = Arc::new(AtomicBool::new(false));
    let ingress_done_clone = Arc::clone(&ingress_done);
    let alpha_done = Arc::new(AtomicBool::new(false));
    let alpha_done_clone = Arc::clone(&alpha_done);

    let ingress_pub = ingress_ring.publisher();
    let mut ingress_cons = ingress_ring.consumer();
    let egress_pub = egress_ring.publisher();
    let mut egress_cons = egress_ring.consumer();

    println!("  [4/5] Spawning pinned worker threads (Core 1: Ingress, Core 2: Alpha, Core 3: Egress)...");

    let alpha_handle = thread::spawn(move || {
        set_affinity(2);
        let mut locate_states = Vec::with_capacity(MAX_LOCATES);
        for _ in 0..MAX_LOCATES {
            locate_states.push(LocateState::default());
        }
        let mut lobs = Vec::with_capacity(MAX_LOCATES);
        for _ in 0..MAX_LOCATES {
            lobs.push(None);
        }

        let mut signals_count: u64 = 0;
        let mut orders_count: u64 = 0;
        let mut cancels_count: u64 = 0;

        loop {
            let drained = ingress_cons.drain(256, |event| {
                let locate = event.stock_locate as usize;
                if locate >= MAX_LOCATES {
                    return;
                }
                match event.kind {
                    EventKind::AddOrder
                    | EventKind::AddOrderMpid
                    | EventKind::OrderExecuted
                    | EventKind::OrderExecutedWithPrice
                    | EventKind::OrderCancel
                    | EventKind::OrderDelete
                    | EventKind::OrderReplace => {}
                    _ => return,
                }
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
                if decision.action == SignalAction::None {
                    return;
                }
                signals_count += 1;
                let mut token_buf = [0u8; 14];
                format_order_token(decision.order_token, &mut token_buf);
                let seq = egress_pub.claim_spin();
                let frame_slot = egress_pub.get_mut(seq);
                match decision.action {
                    SignalAction::EnterBuy => {
                        let len = format_enter_order_simd(
                            &token_buf,
                            SIDE_BUY,
                            decision.shares,
                            &state.symbol,
                            decision.price,
                            config.time_in_force,
                            &config.firm_id,
                            &mut frame_slot.data,
                        );
                        frame_slot.len = len;
                        orders_count += 1;
                    }
                    SignalAction::EnterSell => {
                        let len = format_enter_order_simd(
                            &token_buf,
                            SIDE_SELL,
                            decision.shares,
                            &state.symbol,
                            decision.price,
                            config.time_in_force,
                            &config.firm_id,
                            &mut frame_slot.data,
                        );
                        frame_slot.len = len;
                        orders_count += 1;
                    }
                    SignalAction::CancelBid | SignalAction::CancelAsk => {
                        let len = format_cancel_order_simd(
                            &token_buf,
                            decision.shares,
                            &mut frame_slot.data,
                        );
                        frame_slot.len = len;
                        cancels_count += 1;
                    }
                    SignalAction::None => {}
                }
                egress_pub.publish(seq);
            });

            if drained == 0 && ingress_done_clone.load(Ordering::Acquire) {
                break;
            }
        }
        alpha_done_clone.store(true, Ordering::Release);
        (signals_count, orders_count, cancels_count)
    });

    let egress_handle = thread::spawn(move || {
        set_affinity(3);
        let mut dispatched_frames: u64 = 0;
        loop {
            let drained = egress_cons.drain(256, |_frame| {
                dispatched_frames += 1;
            });
            if drained == 0 && alpha_done.load(Ordering::Acquire) {
                break;
            }
        }
        dispatched_frames
    });

    println!("  [5/5] Replaying ITCH stream into Ingress pipeline on Core 1...");
    set_affinity(1);
    let replay_start = Instant::now();
    let mmap_slice = &mmap[..];
    let total_bytes = mmap_slice.len();
    let mut pos = 0;
    let mut msg_count: u64 = 0;
    let mut parsed_events: u64 = 0;

    let mut temp_event = MarketEvent::default();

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

        if parse_itch_message(msg_buf, &mut temp_event) {
            parsed_events += 1;
            let seq = ingress_pub.claim_spin();
            let slot = ingress_pub.get_mut(seq);
            *slot = temp_event;
            ingress_pub.publish(seq);
        }
    }

    ingress_done.store(true, Ordering::Release);

    let (signals_count, orders_count, cancels_count) = alpha_handle.join().unwrap();
    let dispatched_frames = egress_handle.join().unwrap();

    let replay_duration = replay_start.elapsed();
    let secs = replay_duration.as_secs_f64();

    println!();
    println!("  +=============================================================================+");
    println!("  |                  P I P E L I N E   R E S U L T S                            |");
    println!("  +=============================================================================+");
    println!("  Total ITCH Messages : {}", msg_count);
    println!("  Parsed Order Events : {}", parsed_events);
    println!("  Processed Bytes     : {} ({:.2} MB)", pos, pos as f64 / (1024.0 * 1024.0));
    println!("  Pipeline Duration   : {:.3} s", secs);
    if secs > 0.0 {
        let msg_throughput = (msg_count as f64 / secs) / 1_000_000.0;
        let io_throughput = (pos as f64 / secs) / (1024.0 * 1024.0);
        let event_throughput = (parsed_events as f64 / secs) / 1_000_000.0;
        println!("  Msg Throughput      : {:.2} M msgs/sec", msg_throughput);
        println!("  Event Throughput    : {:.2} M events/sec", event_throughput);
        println!("  I/O Throughput      : {:.2} MB/sec", io_throughput);
    }
    println!();
    println!("  +--------------------------- ALPHA & ORDER EGRESS ----------------------------+");
    println!("  Alpha Decisions     : {}", signals_count);
    println!("  OUCH EnterOrder (O) : {}", orders_count);
    println!("  OUCH CancelOrder (X): {}", cancels_count);
    println!("  Dispatched Frames   : {}", dispatched_frames);
    println!("  +=============================================================================+");
    println!();
}
