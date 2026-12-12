#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::needless_range_loop)]
use std::env;
use std::fs::File;
use std::process;
use std::time::Instant;
use aw_core::profile::probes::rdtsc;
use aw_exchange::order::MarketEvent;
use dem_core::engine::DemEngine;
use dem_core::types::DemConfig;
use memmap2::MmapOptions;

fn calibrate_tsc() -> f64 {
    let t0 = Instant::now();
    let c0 = rdtsc();
    while t0.elapsed().as_millis() < 50 {}
    let elapsed = t0.elapsed().as_secs_f64();
    let c1 = rdtsc();
    (c1.saturating_sub(c0)) as f64 / elapsed
}

fn percentile(sorted: &[u64], pct: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 * pct / 100.0).round() as usize).min(sorted.len() - 1);
    sorted[idx]
}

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
    println!("  |           D E M   (D E U S   E X   M A C H I N A)   E N G I N E             |");
    println!("  |                                                                             |");
    println!("  |   Zero-Allocation Tick-To-Trade (T2T) Alpha & OUCH 5.0 Direct SIMD Egress   |");
    println!("  |   Microstructure Alpha: Order Flow Imbalance (OFI) + Microprice Deltas      |");
    println!("  |   Target CPU: Intel Xeon Platinum 8481C (Sapphire Rapids @ 2.70 GHz AVX-512)|");
    println!("  +=============================================================================+");
    println!();

    println!("  [1/4] Calibrating TSC hardware timer...");
    let tsc_hz = calibrate_tsc();
    let tsc_ghz = tsc_hz / 1_000_000_000.0;
    println!("        TSC Frequency : {:.4} GHz ({:.2} cycles/ns)", tsc_ghz, tsc_ghz);

    println!("  [2/4] Opening NASDAQ ITCH 5.0 binary tape: {}", file_path);
    let file = match File::open(&file_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("[error] cannot open file {}: {}", file_path, e);
            process::exit(1);
        }
    };
    let file_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    println!("        File Size     : {} bytes ({:.2} GB)", file_len, file_len as f64 / (1024.0 * 1024.0 * 1024.0));

    println!("  [3/4] Memory-mapping tape and initializing zero-allocation DEM engine...");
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

    let mut engine = DemEngine::new(config);
    let mut market_event = MarketEvent::default();
    let mut latencies: Vec<u64> = Vec::with_capacity(1_000_000);

    let mmap_slice = &mmap[..];
    let total_bytes = mmap_slice.len();
    let mut pos = 0;
    let mut msg_count: u64 = 0;

    println!("  [4/4] Executing sub-microsecond T2T loop...");
    let replay_start = Instant::now();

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

        if let Some(telem) = engine.process_itch_raw(msg_buf, &mut market_event) {
            latencies.push(telem.latency_cycles);
        }
    }

    let replay_duration = replay_start.elapsed();
    let secs = replay_duration.as_secs_f64();

    latencies.sort_unstable();

    let total_signals = engine.total_signals;
    let total_orders = engine.total_orders;
    let total_cancels = engine.total_cancels;

    let min_c = latencies.first().copied().unwrap_or(0);
    let p50_c = percentile(&latencies, 50.0);
    let p90_c = percentile(&latencies, 90.0);
    let p99_c = percentile(&latencies, 99.0);
    let p999_c = percentile(&latencies, 99.9);
    let max_c = latencies.last().copied().unwrap_or(0);
    let mean_c = if !latencies.is_empty() {
        latencies.iter().sum::<u64>() as f64 / latencies.len() as f64
    } else {
        0.0
    };

    let cycles_to_ns = |c: f64| c / tsc_ghz;

    println!();
    println!("  +=============================================================================+");
    println!("  |                              R E S U L T S                                  |");
    println!("  +=============================================================================+");
    println!("  Total ITCH Messages : {}", msg_count);
    println!("  Processed Bytes     : {} ({:.2} MB)", pos, pos as f64 / (1024.0 * 1024.0));
    println!("  Replay Duration     : {:.3} s", secs);
    if secs > 0.0 {
        let msg_throughput = (msg_count as f64 / secs) / 1_000_000.0;
        let io_throughput = (pos as f64 / secs) / (1024.0 * 1024.0);
        println!("  Msg Throughput      : {:.2} M msgs/sec", msg_throughput);
        println!("  I/O Throughput      : {:.2} MB/sec", io_throughput);
    }
    println!();
    println!("  +--------------------------- ALPHA & ORDER EGRESS ----------------------------+");
    println!("  Alpha Decisions     : {}", total_signals);
    println!("  OUCH EnterOrder (O) : {}", total_orders);
    println!("  OUCH CancelOrder (X): {}", total_cancels);
    println!("  Total Egress Frames : {}", total_orders + total_cancels);
    println!();
    println!("  +------------------------ TICK-TO-TRADE (T2T) LATENCY ------------------------+");
    println!("  Latency Samples     : {}", latencies.len());
    println!("  Min Latency         : {:>6} cycles ({:>7.2} ns)", min_c, cycles_to_ns(min_c as f64));
    println!("  p50 Latency (Median): {:>6} cycles ({:>7.2} ns)", p50_c, cycles_to_ns(p50_c as f64));
    println!("  p90 Latency         : {:>6} cycles ({:>7.2} ns)", p90_c, cycles_to_ns(p90_c as f64));
    println!("  p99 Latency         : {:>6} cycles ({:>7.2} ns)", p99_c, cycles_to_ns(p99_c as f64));
    println!("  p99.9 Latency       : {:>6} cycles ({:>7.2} ns)", p999_c, cycles_to_ns(p999_c as f64));
    println!("  Max Latency         : {:>6} cycles ({:>7.2} ns)", max_c, cycles_to_ns(max_c as f64));
    println!("  Mean Latency        : {:>6.1} cycles ({:>7.2} ns)", mean_c, cycles_to_ns(mean_c));
    println!("  +=============================================================================+");
    println!();
}
