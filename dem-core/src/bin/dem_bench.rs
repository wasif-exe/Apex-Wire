#![allow(clippy::field_reassign_with_default)]
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::needless_range_loop)]
use std::env;
use std::fs::File;
use std::hint::black_box;
use std::time::Instant;

use aw_core::profile::probes::rdtsc;
use aw_disruptor::Disruptor;
use aw_exchange::order::MarketEvent;
use aw_exchange::soupbintcp::encode_unsequenced_packet;
use dem_core::alpha::evaluate_alpha;
use dem_core::engine::DemEngine;
use dem_core::ouch_simd::{
    format_cancel_order_scalar, format_cancel_order_simd, format_enter_order_scalar,
    format_enter_order_simd, format_order_token,
};
use dem_core::types::{DemConfig, LocateState};
use memmap2::MmapOptions;

fn calibrate_tsc() -> f64 {
    let t0 = Instant::now();
    let c0 = rdtsc();
    while t0.elapsed().as_millis() < 50 {}
    let elapsed = t0.elapsed().as_secs_f64();
    let c1 = rdtsc();
    (c1.saturating_sub(c0)) as f64 / elapsed
}

#[derive(Default, Clone, Copy)]
struct BenchStat {
    min: u64,
    p25: u64,
    p50: u64,
    p75: u64,
    p90: u64,
    p99: u64,
    p999: u64,
    p9999: u64,
    max: u64,
    mean: f64,
    stddev: f64,
    
}

fn compute_stats(cycles: &mut [u64]) -> BenchStat {
    if cycles.is_empty() {
        return BenchStat::default();
    }
    cycles.sort_unstable();
    let n = cycles.len();
    let sum: u64 = cycles.iter().sum();
    let mean = sum as f64 / n as f64;
    let var: f64 = cycles.iter().map(|&x| (x as f64 - mean).powi(2)).sum::<f64>() / n as f64;
    let stddev = var.sqrt();

    BenchStat {
        min: cycles[0],
        p25: cycles[(n * 25) / 100],
        p50: cycles[(n * 50) / 100],
        p75: cycles[(n * 75) / 100],
        p90: cycles[(n * 90) / 100],
        p99: cycles[(n * 99) / 100],
        p999: cycles[(n * 999) / 1000],
        p9999: cycles[(n * 9999) / 10000],
        max: cycles[n - 1],
        mean,
        stddev,
        
    }
}

fn print_histogram(samples: &[u64], bins_count: usize, title: &str, tsc_ghz: f64) {
    if samples.is_empty() {
        return;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();

    let p99_idx = (sorted.len() * 99) / 100;
    let min_val = sorted[0];
    let max_val = sorted[p99_idx].max(min_val + bins_count as u64);
    let bin_width = ((max_val - min_val) as f64 / bins_count as f64).max(1.0);

    let mut counts = vec![0usize; bins_count];
    let mut overflow = 0usize;

    for &s in &sorted {
        if s >= max_val {
            overflow += 1;
        } else {
            let bin = (((s - min_val) as f64 / bin_width) as usize).min(bins_count - 1);
            counts[bin] += 1;
        }
    }

    let max_count = *counts.iter().max().unwrap_or(&1).max(&1);
    let bar_max_len = 50usize;

    println!("\n================================================================================");
    println!(" LATENCY DISTRIBUTION HISTOGRAM (Cycles / ns) - {}", title);
    println!("================================================================================");
    println!("  Bin Range (Cycles)       | Bin Range (ns)         | Count       | Pct   | Distribution");
    println!("---------------------------+------------------------+-------------+-------+---------------------------------------------------");

    let mut cum_pct = 0.0;
    for i in 0..bins_count {
        let b_start_c = min_val + (i as f64 * bin_width) as u64;
        let b_end_c = min_val + ((i + 1) as f64 * bin_width) as u64;
        let b_start_ns = b_start_c as f64 / tsc_ghz;
        let b_end_ns = b_end_c as f64 / tsc_ghz;
        let c = counts[i];
        let pct = (c as f64 / sorted.len() as f64) * 100.0;
        cum_pct += pct;
        let bar_len = ((c as f64 / max_count as f64) * bar_max_len as f64) as usize;
        let bar: String = "#".repeat(bar_len);

        println!(
            "  [{:6} c - {:6} c) | [{:7.2} ns - {:7.2} ns) | {:11} | {:5.2}% | {}",
            b_start_c, b_end_c, b_start_ns, b_end_ns, c, pct, bar
        );
    }

    if overflow > 0 {
        let pct = (overflow as f64 / sorted.len() as f64) * 100.0;
        cum_pct += pct;
        println!(
            "  [>{:5} c            ] | [>{:6.2} ns            ] | {:11} | {:5.2}% | (Tail > p99)",
            max_val,
            max_val as f64 / tsc_ghz,
            overflow,
            pct
        );
    }
    println!("---------------------------+------------------------+-------------+-------+---------------------------------------------------");
    println!("  Total Samples: {:<12} Cumulative Coverage: {:.2}%\n", sorted.len(), cum_pct);
}

fn bench_rdtsc_overhead(iters: usize) -> BenchStat {
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = rdtsc();
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_order_token(iters: usize) -> BenchStat {
    let mut buf = [0u8; 14];
    let mut samples = Vec::with_capacity(iters);
    for i in 0..iters {
        let tok = i as u64;
        let t0 = rdtsc();
        format_order_token(black_box(tok), black_box(&mut buf));
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_enter_order_scalar(iters: usize) -> BenchStat {
    let token = *b"DEM00000000001";
    let stock = *b"AAPL    ";
    let firm = *b"APEX";
    let mut out = [0u8; 64];
    let mut samples = Vec::with_capacity(iters);

    for _ in 0..iters {
        let t0 = rdtsc();
        let _ = format_enter_order_scalar(
            black_box(&token),
            black_box(b'B'),
            black_box(100),
            black_box(&stock),
            black_box(1500000),
            black_box(0),
            black_box(&firm),
            black_box(&mut out),
        );
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_enter_order_simd(iters: usize) -> BenchStat {
    let token = *b"DEM00000000001";
    let stock = *b"AAPL    ";
    let firm = *b"APEX";
    let mut out = [0u8; 64];
    let mut samples = Vec::with_capacity(iters);

    for _ in 0..iters {
        let t0 = rdtsc();
        let _ = format_enter_order_simd(
            black_box(&token),
            black_box(b'B'),
            black_box(100),
            black_box(&stock),
            black_box(1500000),
            black_box(0),
            black_box(&firm),
            black_box(&mut out),
        );
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_cancel_order_scalar(iters: usize) -> BenchStat {
    let token = *b"DEM00000000001";
    let mut out = [0u8; 64];
    let mut samples = Vec::with_capacity(iters);

    for _ in 0..iters {
        let t0 = rdtsc();
        let _ = format_cancel_order_scalar(
            black_box(&token),
            black_box(100),
            black_box(&mut out),
        );
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_cancel_order_simd(iters: usize) -> BenchStat {
    let token = *b"DEM00000000001";
    let mut out = [0u8; 64];
    let mut samples = Vec::with_capacity(iters);

    for _ in 0..iters {
        let t0 = rdtsc();
        let _ = format_cancel_order_simd(
            black_box(&token),
            black_box(100),
            black_box(&mut out),
        );
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_alpha_eval(iters: usize) -> BenchStat {
    let config = DemConfig::default();
    let mut locate = LocateState::default();
    locate.symbol = *b"AAPL    ";
    locate.best_bid_p = 1500000;
    locate.best_bid_q = 500;
    locate.best_ask_p = 1500100;
    locate.best_ask_q = 500;
    locate.last_microprice = 1500050.0;

    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        locate.prev_bid_p = locate.best_bid_p;
        locate.prev_bid_q = locate.best_bid_q;
        locate.prev_ask_p = locate.best_ask_p;
        locate.prev_ask_q = locate.best_ask_q;
        locate.best_bid_p = 1500000;
        locate.best_bid_q = 800;
        let t0 = rdtsc();
        let _ = evaluate_alpha(black_box(&mut locate), black_box(&config), black_box(1));
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn bench_disruptor_throughput(iters: usize) -> (f64, f64) {
    let ring = match Disruptor::<u64>::new(65536) {
        Ok(r) => r,
        Err(_) => return (0.0, 0.0),
    };
    let publ = ring.publisher();
    let mut cons = ring.consumer();

    let t0 = Instant::now();
    let mut total_drained = 0u64;

    for i in 0..iters {
        let seq = publ.claim_spin();
        *publ.get_mut(seq) = i as u64;
        publ.publish(seq);

        let n = cons.drain(256, |_val| {});
        total_drained += n;
    }

    while total_drained < iters as u64 {
        let n = cons.drain(256, |_val| {});
        total_drained += n;
    }

    let elapsed = t0.elapsed().as_secs_f64();
    let msgs_per_sec = total_drained as f64 / elapsed;
    let ns_per_msg = (elapsed * 1e9) / total_drained as f64;
    (msgs_per_sec, ns_per_msg)
}

fn bench_soup_framing(iters: usize) -> BenchStat {
    let mut out = [0u8; 64];
    let payload = [0x55u8; 40];
    let mut samples = Vec::with_capacity(iters);

    for _ in 0..iters {
        let t0 = rdtsc();
        let _ = encode_unsequenced_packet(black_box(&payload), black_box(&mut out));
        let t1 = rdtsc();
        samples.push(t1.saturating_sub(t0));
    }
    compute_stats(&mut samples)
}

fn run_real_tape_t2t_bench(tape_path: &str, limit_msgs: u64, tsc_ghz: f64) {
    println!("\n================================================================================");
    println!(" REAL TAPE TICK-TO-TRADE (T2T) LATENCY BENCHMARK");
    println!(" Tape: {} | Limit: {} messages", tape_path, limit_msgs);
    println!("================================================================================");

    let file = match File::open(tape_path) {
        Ok(f) => f,
        Err(e) => {
            println!("  [WARN] Failed to open tape file {}: {}", tape_path, e);
            return;
        }
    };

    let mmap = unsafe {
        match MmapOptions::new().map(&file) {
            Ok(m) => m,
            Err(e) => {
                println!("  [WARN] Failed to mmap tape file {}: {}", tape_path, e);
                return;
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

    let buf_len = mmap.len();
    println!(" Tape memory-mapped: {:.2} MB ({} bytes)", buf_len as f64 / (1024.0 * 1024.0), buf_len);

    let config = DemConfig {
        ofi_threshold: 300,
        microprice_delta_threshold: 1.0,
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
    let mut t2t_samples: Vec<u64> = Vec::with_capacity(1_000_000);

    let mmap_slice = &mmap[..];
    let total_bytes = mmap_slice.len();
    let mut pos = 0;
    let mut msg_count = 0u64;

    let t_start = Instant::now();

    while pos + 2 <= total_bytes {
        if limit_msgs > 0 && msg_count >= limit_msgs {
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
            t2t_samples.push(telem.latency_cycles);
        }
    }

    let elapsed = t_start.elapsed().as_secs_f64();
    let msgs_per_sec = msg_count as f64 / elapsed;

    println!(" Processed {} ITCH messages in {:.3} s ({:.2}M msgs/sec)", msg_count, elapsed, msgs_per_sec / 1e6);
    println!(" Total Trade Signals Generated & Dispatched: {}", engine.total_signals);
    println!(" Enter Orders (O): {} | Cancel Orders (X): {}", engine.total_orders, engine.total_cancels);

    let stats = compute_stats(&mut t2t_samples);

    println!("\n--------------------------------------------------------------------------------");
    println!(" COMPLETE TICK-TO-TRADE (T2T) LATENCY METRICS");
    println!("--------------------------------------------------------------------------------");
    println!("  Metric       | Cycles       | Time (ns)");
    println!("---------------+--------------+---------------");
    println!("  Min          | {:12} | {:10.2} ns", stats.min, stats.min as f64 / tsc_ghz);
    println!("  p25          | {:12} | {:10.2} ns", stats.p25, stats.p25 as f64 / tsc_ghz);
    println!("  p50 (Median) | {:12} | {:10.2} ns", stats.p50, stats.p50 as f64 / tsc_ghz);
    println!("  p75          | {:12} | {:10.2} ns", stats.p75, stats.p75 as f64 / tsc_ghz);
    println!("  p90          | {:12} | {:10.2} ns", stats.p90, stats.p90 as f64 / tsc_ghz);
    println!("  p99          | {:12} | {:10.2} ns", stats.p99, stats.p99 as f64 / tsc_ghz);
    println!("  p99.9        | {:12} | {:10.2} ns", stats.p999, stats.p999 as f64 / tsc_ghz);
    println!("  p99.99       | {:12} | {:10.2} ns", stats.p9999, stats.p9999 as f64 / tsc_ghz);
    println!("  Max          | {:12} | {:10.2} ns", stats.max, stats.max as f64 / tsc_ghz);
    println!("  Mean         | {:12.2} | {:10.2} ns", stats.mean, stats.mean / tsc_ghz);
    println!("  StdDev       | {:12.2} | {:10.2} ns", stats.stddev, stats.stddev / tsc_ghz);
    println!("--------------------------------------------------------------------------------");

    print_histogram(&t2t_samples, 8, "Live NASDAQ ITCH 5.0 Tape Replay", tsc_ghz);
}

fn print_stat_row(name: &str, stat: &BenchStat, tsc_ghz: f64) {
    println!(
        "  {:<26} | {:5} c ({:5.1} ns) | {:5} c ({:5.1} ns) | {:5} c ({:5.1} ns) | {:5} c ({:5.1} ns) | {:6.1} c ({:5.1} ns)",
        name,
        stat.min,
        stat.min as f64 / tsc_ghz,
        stat.p50,
        stat.p50 as f64 / tsc_ghz,
        stat.p90,
        stat.p90 as f64 / tsc_ghz,
        stat.p99,
        stat.p99 as f64 / tsc_ghz,
        stat.mean,
        stat.mean / tsc_ghz,
    );
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let iters = 1_000_000;
    let tape_path = args.get(1).map(|s| s.as_str()).unwrap_or("data/07302019.NASDAQ_ITCH50");
    let limit_msgs = args
        .get(2)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(10_000_000);

    let tsc_hz = calibrate_tsc();
    let tsc_ghz = tsc_hz / 1_000_000_000.0;

    println!("================================================================================");
    println!(" DEM (DEUS EX MACHINA) - ULTRA-LOW-LATENCY SUB-SYSTEM MICROBENCHMARKS");
    println!(" Target Architecture: Intel Sapphire Rapids @ {:.4} GHz (AVX-512)", tsc_ghz);
    println!(" Iterations per Sub-System: {}", iters);
    println!("================================================================================");
    println!("  Component                  | Min Latency     | p50 (Median)    | p90             | p99             | Mean");
    println!("-----------------------------+-----------------+-----------------+-----------------+-----------------+-----------------------");

    let rdtsc_stat = bench_rdtsc_overhead(iters);
    print_stat_row("RDTSC Overhead", &rdtsc_stat, tsc_ghz);

    let token_stat = bench_order_token(iters);
    print_stat_row("Order Token Format", &token_stat, tsc_ghz);

    let enter_scalar_stat = bench_enter_order_scalar(iters);
    print_stat_row("OUCH Enter (Scalar)", &enter_scalar_stat, tsc_ghz);

    let enter_simd_stat = bench_enter_order_simd(iters);
    print_stat_row("OUCH Enter (SIMD)", &enter_simd_stat, tsc_ghz);

    let cancel_scalar_stat = bench_cancel_order_scalar(iters);
    print_stat_row("OUCH Cancel (Scalar)", &cancel_scalar_stat, tsc_ghz);

    let cancel_simd_stat = bench_cancel_order_simd(iters);
    print_stat_row("OUCH Cancel (SIMD)", &cancel_simd_stat, tsc_ghz);

    let alpha_stat = bench_alpha_eval(iters);
    print_stat_row("Alpha OFI Evaluation", &alpha_stat, tsc_ghz);

    let soup_stat = bench_soup_framing(iters);
    print_stat_row("SoupBinTCP Framing", &soup_stat, tsc_ghz);

    println!("-----------------------------+-----------------+-----------------+-----------------+-----------------+-----------------------");

    let (disruptor_mops, disruptor_ns) = bench_disruptor_throughput(10_000_000);
    println!("\n  SPSC Disruptor Queue Throughput: {:.2} Million ops/sec ({:.2} ns/op)", disruptor_mops / 1e6, disruptor_ns);

    run_real_tape_t2t_bench(tape_path, limit_msgs, tsc_ghz);
}
