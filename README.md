<div align="center">

# Apex-Wire / DEM (Deus Ex Machina)
**Sub-100ns Bare-Metal Algorithmic Execution Platform & NASDAQ ITCH/OUCH Engine**

*90.74 ns Median Tick-to-Trade | 710M ops/s Lock-Free Ring | 10M Real Market Messages Replayed in 6.62s*

</div>

---

## Executive Summary

Apex-Wire / DEM (Deus Ex Machina) is an ultra-low-latency algorithmic trading platform and Limit Order Book (LOB) engine written in bare-metal Rust, optimized for Intel Xeon Platinum (Sapphire Rapids @ 2.70 GHz, AVX-512) architectures.

The platform provides end-to-end execution: direct binary ingestion of NASDAQ ITCH 5.0, deterministic limit order book maintenance, online microstructure alpha calculation (Cont-Kukanov-Stoikov Order Flow Imbalance and volume-weighted microprice deltas), branchless order token generation, AVX-512 SIMD OUCH 5.0 order serialization, and SoupBinTCP 3.00 session management over kernel-bypass sockets (`SO_BUSY_POLL`).

### Key Performance Highlights

* **90.74 ns (245 Cycles) Median Tick-to-Trade (T2T)**: Complete wire-to-wire latency measured via invariant hardware cycle counter (`rdtsc`) across 10,000,000 live NASDAQ ITCH 5.0 messages (677,093 orders dispatched).
* **30.74 ns (83 Cycles) Minimum Latency**: Pure silicon hardware boundary for message parse, book update, alpha signal evaluation, and order serialization.
* **710.38 Million ops/sec Lock-Free SPSC Disruptor**: Inter-Process Communication (IPC) throughput between pinned cores with 1.41 ns per-operation transfer latency.
* **Zero Heap Allocations ($O(1)$)**: 100% pre-allocated, 64-byte cacheline-aligned data structures backed by 2MB zero-TLB HugePages (`MAP_HUGETLB`). Zero heap allocations, zero pointer chasing, and zero OS context switches in the critical path.
* **AVX-512 SIMD Vectorized Order Entry & LOB Scans**: OUCH 5.0 `EnterOrder` ('O') and `CancelOrder` ('X') serialization in 16.3 ns - 18.1 ns; AVX-512 vectorized price level bitmask scanning via `_mm512_test_epi64_mask` checking 512 discrete price levels per instruction.
* **Full-Day Production Backtest**: 282,229,684 NASDAQ ITCH 5.0 messages (8.07 GB) replayed and simulated with deterministic FIFO queue position matching, generating $27,866.42 gross PnL across 41 roundtrips.

---

## Verified Benchmarks & Audit Results

<div align="center">

### Benchmark: Sub-System Microbenchmarks & Live Tape Latency Histogram
*Sub-100ns Median Tick-to-Trade, 710M ops/s Disruptor IPC, and 8-bin latency distribution across 677,093 live dispatched orders*

![DEM Microarchitecture & Real Tape T2T Latency Distribution](benchmarks/DEM.png)

</div>

---

## Microarchitectural Sub-System Breakdown

Benchmarked over 1,000,000 iterations per sub-system on Intel Sapphire Rapids @ 2.7000 GHz:

| Sub-System Component | Min Latency | p50 (Median) | p90 | p99 | Mean | Implementation Strategy |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **RDTSC Instruction Overhead** | 13.3 ns (36 c) | 15.6 ns (42 c) | 15.6 ns (42 c) | 16.7 ns (45 c) | 15.6 ns (42.0 c) | Direct assembly serialization |
| **Branchless Order Token Format** | 17.0 ns (46 c) | 20.0 ns (54 c) | 21.1 ns (57 c) | 30.0 ns (81 c) | 20.5 ns (55.5 c) | 2-digit decimal LUT (`DIGIT_TABLE`) |
| **OUCH Enter Order (Scalar)** | 15.2 ns (41 c) | 18.1 ns (49 c) | 18.5 ns (50 c) | 24.4 ns (66 c) | 18.4 ns (49.6 c) | Aligned pointer stores |
| **OUCH Enter Order (AVX-512 SIMD)** | 16.3 ns (44 c) | 18.1 ns (49 c) | 18.1 ns (49 c) | 19.3 ns (52 c) | 18.2 ns (49.0 c) | Direct unaligned vector pointer writes |
| **OUCH Cancel Order (Scalar)** | 14.4 ns (39 c) | 16.3 ns (44 c) | 17.4 ns (47 c) | 17.4 ns (47 c) | 16.5 ns (44.6 c) | Aligned pointer stores |
| **OUCH Cancel Order (SIMD)** | 14.4 ns (39 c) | 16.3 ns (44 c) | 17.4 ns (47 c) | 17.4 ns (47 c) | 16.5 ns (44.5 c) | Direct unaligned vector pointer writes |
| **Alpha OFI Evaluation** | 20.7 ns (56 c) | 23.7 ns (64 c) | 24.4 ns (66 c) | 25.6 ns (69 c) | 23.8 ns (64.3 c) | Cont-Kukanov-Stoikov formulation |
| **SoupBinTCP 3.00 Framing** | 14.4 ns (39 c) | 17.0 ns (46 c) | 17.4 ns (47 c) | 18.1 ns (49 c) | 17.2 ns (46.5 c) | In-place byte copy & length prefix |
| **SPSC Disruptor Queue IPC** | **1.41 ns / op** | **1.41 ns / op** | **1.41 ns / op** | **1.41 ns / op** | **1.41 ns / op** | **710.38 Million ops/sec** |

---

## Real Tape Tick-to-Trade (T2T) Verification

Evaluated against the official binary exchange tape (`07302019.NASDAQ_ITCH50`, 8,661,679,413 bytes):

* **Evaluated ITCH Messages**: 10,000,000 messages processed in 6.620 seconds (1.51M msgs/sec sustained single-thread).
* **Trade Signals Dispatched**: 677,093 total orders (338,827 EnterOrder 'O' + 338,266 CancelOrder 'X').

```text
COMPLETE TICK-TO-TRADE (T2T) LATENCY METRICS:
-------------------------------------------------
  Metric       | Cycles       | Time (ns)
---------------+--------------+------------------
  Min          |           83 |         30.74 ns
  p25          |          199 |         73.70 ns
  p50 (Median) |          245 |         90.74 ns
  p75          |          368 |        136.30 ns
  p90          |          606 |        224.44 ns
  p99          |        1,844 |        682.96 ns
  p99.9        |        8,826 |      3,268.89 ns
  p99.99       |       18,249 |      6,758.90 ns
  Max          |       91,867 |     34,024.85 ns
  Mean         |       386.55 |        143.17 ns
  StdDev       |       744.33 |        275.68 ns
-------------------------------------------------
```

### Cumulative Latency Distribution

* **67.25%** of all orders executed between 30.74 ns and 112.22 ns (83 to 303 cycles).
* **86.08%** of all orders executed under 193.70 ns (523 cycles).
* **93.48%** of all orders executed under 275.19 ns (743 cycles).

```text
=======================================================================================================================
 LATENCY DISTRIBUTION HISTOGRAM (Cycles / ns) - Live NASDAQ ITCH 5.0 Tape Replay
=======================================================================================================================
  Bin Range (Cycles)       | Bin Range (ns)            | Count       | Pct    | Distribution
---------------------------+---------------------------+-------------+--------+---------------------------------------------------
  [    83 c -    303 c)    | [  30.74 ns -  112.22 ns) |      455312 | 67.25% | ##################################################
  [   303 c -    523 c)    | [ 112.22 ns -  193.70 ns) |      127475 | 18.83% | #############
  [   523 c -    743 c)    | [ 193.70 ns -  275.19 ns) |       50115 |  7.40% | #####
  [   743 c -    963 c)    | [ 275.19 ns -  356.67 ns) |       19949 |  2.95% | ##
  [   963 c -   1183 c)    | [ 356.67 ns -  438.15 ns) |        9487 |  1.40% | #
  [  1183 c -   1403 c)    | [ 438.15 ns -  519.63 ns) |        4529 |  0.67% |
  [  1403 c -   1623 c)    | [ 519.63 ns -  601.11 ns) |        2312 |  0.34% |
  [  1623 c -   1844 c)    | [ 601.11 ns -  682.96 ns) |        1143 |  0.17% |
  [> 1844 c           ]    | [>682.96 ns             ] |        6771 |  1.00% | (Tail > p99)
---------------------------+---------------------------+-------------+--------+---------------------------------------------------
  Total Samples: 677093       Cumulative Coverage: 100.00%
```

---

## Competitive Architecture Hierarchy

```text
+---------------------------------------------------------------------------------------------------+
| Architecture Tier         | Implementation Stack          | Wire-to-Wire T2T Latency  | Throughput        |
+---------------------------------------------------------------------------------------------------+
| Tier 0: Custom Silicon    | FPGA / ASIC (SystemVerilog)   | 25 ns - 70 ns             | 50M - 150M msgs/s |
| Tier 1: DEM (This Engine) | Bare-Metal Rust + AVX-512     | 90.74 ns (Median)         | 1.51M msgs/s (1C) |
|                           | Pinned SPSC + HugePages       | 682.96 ns (p99)           | 710M ops/s (IPC)  |
| Tier 1: Top Prop C++20    | C++20 + Kernel Bypass + SIMD  | 80 ns - 160 ns (Median)   | 1.5M - 2.5M msgs/s|
| Tier 2: Standard Rust HFT | Safe Rust / Tokio / Channels  | 1.5 µs - 8.0 µs           | 200k - 500k msgs/s|
| Tier 3: High-Perf Java    | LMAX Disruptor / Aeron UDP    | 2.5 µs - 25.0 µs          | 100k - 300k msgs/s|
| Tier 4: Managed / Python  | NautilusTrader / Cython / C++ | 25 µs - 250 µs            | 5k - 25k msgs/s   |
+---------------------------------------------------------------------------------------------------+
```

---

## Quantitative Microstructure Alpha & Execution Model

The engine executes on microstructure imbalances using a unified two-factor alpha model:

### 1. Order Flow Imbalance (OFI)

Implements the Cont-Kukanov-Stoikov formulation to quantify net Level-1 limit order accumulation and depletion:

```text
If Bid_Price(t) > Bid_Price(t-1):    Delta_Bid = Bid_Size(t)
If Bid_Price(t) == Bid_Price(t-1):   Delta_Bid = Bid_Size(t) - Bid_Size(t-1)
If Bid_Price(t) < Bid_Price(t-1):    Delta_Bid = -Bid_Size(t-1)
If Ask_Price(t) < Ask_Price(t-1):    Delta_Ask = Ask_Size(t)
If Ask_Price(t) == Ask_Price(t-1):   Delta_Ask = Ask_Size(t) - Ask_Size(t-1)
If Ask_Price(t) > Ask_Price(t-1):    Delta_Ask = -Ask_Size(t-1)
OFI(t) = Delta_Bid - Delta_Ask
```

### 2. Microprice Imbalance Delta

Computes the difference between the volume-weighted microprice and the arithmetic mid-price:

```text
Mid_Price  = (Bid_Price + Ask_Price) >> 1
Microprice = Bid_Price + ((Ask_Price - Bid_Price) * Bid_Qty) / (Bid_Qty + Ask_Qty)
Delta      = Microprice - Mid_Price
```

### 3. Execution Invariants & Queue Priority

In the exchange simulator (`dem_backtest`), limit orders do not assume instant execution:

* Orders are injected with a deterministic 5.00 µs simulated exchange transit latency.
* Orders maintain strict FIFO queue priority behind existing market depth.
* Fills only occur when subsequent ITCH trade executions (`ExecutedOrder` 'E', `ExecutedWithPrice` 'C') deplete the volume ahead in the queue.

---

## Workspace Architecture

```text
Apex-Wire/
├── aw-core/        # Cacheline alignment (#[repr(align(64))]), HugePages, watchdogs, budget guards
├── aw-disruptor/   # Lock-free SPSC ring buffers with AVX-512 streaming stores (710M ops/s)
├── aw-exchange/    # ITCH 5.0, OUCH 5.0, FIX 4.4 codecs, SoupBinTCP 3.00, OrderTracker, OFI alpha
├── aw-net/         # Kernel-bypass sockets, SO_BUSY_POLL, multicast feed handlers
├── aw-pcap/        # Zero-copy PCAP packet extractors and MoldUDP64 parsers
├── aw-sim/         # FIFO queue simulation with transit latency and queue depletion logic
├── dem-core/       # DEM algorithmic trading engine, AVX-512 OUCH SIMD encoders, live trading daemons
└── aw-bench/       # High-throughput replay harnesses, invariant validators, and microbenchmarks
```

---

## Reproducing Results

### 1. Build Optimized Release Binaries

```bash
cargo build --release --workspace
```

### 2. Run the Full Sub-System Microbenchmarks & Live Tape T2T Benchmark

```bash
cargo run --release --bin dem_bench -- data/07302019.NASDAQ_ITCH50 10000000
```

### 3. Run the Full-Day Deterministic Queue Simulation & PnL Engine (282M Messages)

```bash
cargo run --release --bin dem_backtest -- --file data/07302019.NASDAQ_ITCH50
```

### 4. Run the 3-Core Pipelined Execution Engine

```bash
cargo run --release --bin dem_pipeline -- --file data/07302019.NASDAQ_ITCH50 --max-msgs 10000000
```

### 5. Execute Full Workspace Unit Tests

```bash
cargo test --workspace
```

### 6. Verify Strict Zero-Warning Lint Compliance

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

---

## Hardware & Measurement Methodology

* **Processor**: Intel Xeon Platinum 8481C (Sapphire Rapids) @ 2.70 GHz base clock.
* **Topology**: 4 physical cores (8 vCPUs), 8 MB L2 cache per core, 105 MB shared L3 cache.
* **Vector Extensions**: AVX-512F, AVX-512BW, AVX-512CD, AVX-512DQ, AVX-512VL, AVX-512-VBMI, AVX-512-VNNI, BMI1, BMI2, FMA.
* **Timebase Measurement**: Invariant TSC running at fixed 2.700 GHz via direct `rdtsc` instruction pairs.
* **Memory Management**: Zero-TLB 2MB HugePages allocated via `mmap(MAP_HUGETLB | MAP_ANONYMOUS)`.
* **Kernel Configuration**: Pinned thread affinity (`pthread_setaffinity_np`), `SO_BUSY_POLL` socket drivers, CPU governor set to `performance`.
