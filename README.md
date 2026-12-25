<div align="center">

# Apex-Wire / DEM (Deus Ex Machina)

**Sub-100ns Bare-Metal Algorithmic Execution Platform & NASDAQ ITCH/OUCH Engine**

*92.59 ns Median Tick-to-Trade | 707.34M ops/s Lock-Free Ring | 10M Real Market Messages Replayed in 7.08s*

</div>

---

## Executive Summary

Apex-Wire / DEM (Deus Ex Machina) is an ultra-low-latency algorithmic trading platform and Limit Order Book (LOB) engine written in bare-metal Rust, optimized for Intel Xeon Platinum (Sapphire Rapids @ 2.70 GHz, AVX-512) architectures.

The platform provides deterministic end-to-end execution: direct binary ingestion of NASDAQ ITCH 5.0, deterministic limit order book maintenance, online microstructure alpha calculation (Cont-Kukanov-Stoikov Order Flow Imbalance and volume-weighted microprice deltas), branchless order token generation, AVX-512 SIMD OUCH 5.0 order serialization, and SoupBinTCP 3.00 session management over kernel-bypass sockets (`SO_BUSY_POLL`).

### Key Performance Highlights

* **92.59 ns (250 Cycles) Median Tick-to-Trade (T2T)**: Complete wire-to-wire software latency measured via invariant hardware cycle counter (`rdtsc`) across 10,000,000 live NASDAQ ITCH 5.0 messages (677,093 orders dispatched).
* **28.89 ns (78 Cycles) Minimum Latency**: Pure silicon hardware boundary for message parse, book update, alpha signal evaluation, and order serialization.
* **707.34 Million ops/sec Lock-Free SPSC Disruptor**: Inter-Process Communication (IPC) throughput between pinned cores with 1.41 ns per-operation transfer latency.
* **Zero Heap Allocations ($O(1)$)**: 100% pre-allocated, 64-byte cacheline-aligned data structures backed by 2MB zero-TLB HugePages (`MAP_HUGETLB`). Zero heap allocations, zero pointer chasing, and zero OS context switches in the critical path.
* **AVX-512 SIMD Vectorized Order Entry & LOB Scans**: OUCH 5.0 `EnterOrder` ('O') and `CancelOrder` ('X') serialization in 15.6 ns - 18.1 ns; AVX-512 vectorized price level bitmask scanning via `_mm512_test_epi64_mask` checking 512 discrete price levels per instruction.
* **Multi-Core Pipelined Ingestion**: Pinned 3-core architecture (Ingress on Core 1, Alpha/LOB on Core 2, Egress on Core 3) processing 10,000,000 ITCH messages in 6.446 seconds (1.55M msgs/sec sustained, 1.39M events/sec).

---

## Verified Benchmarks & Audit Results

<div align="center">

### Benchmark: Sub-System Microbenchmarks & Live Tape Latency Histogram
*Sub-100ns Median Tick-to-Trade, 707.34M ops/s Disruptor IPC, and 8-bin latency distribution across 677,093 live dispatched orders*

![DEM Microarchitecture & Real Tape T2T Latency Distribution](benchmarks/DEM6.1.png)

</div>

---

## Microarchitectural Sub-System Breakdown

Benchmarked over 1,000,000 iterations per sub-system on Intel Sapphire Rapids @ 2.7000 GHz:

| Sub-System Component | Min Latency | p50 (Median) | p90 | p99 | Mean | Implementation Strategy |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **RDTSC Instruction Overhead** | 13.3 ns (36 c) | 15.6 ns (42 c) | 15.6 ns (42 c) | 16.3 ns (44 c) | 15.5 ns (41.9 c) | Direct assembly serialization |
| **Branchless Order Token Format** | 17.0 ns (46 c) | 20.7 ns (56 c) | 21.9 ns (59 c) | 23.0 ns (62 c) | 20.9 ns (56.5 c) | 2-digit decimal LUT (`DIGIT_TABLE`) |
| **OUCH Enter Order (Scalar)** | 16.3 ns (44 c) | 18.1 ns (49 c) | 18.1 ns (49 c) | 19.3 ns (52 c) | 18.1 ns (49.0 c) | Aligned pointer stores |
| **OUCH Enter Order (AVX-512 SIMD)** | 15.6 ns (42 c) | 18.1 ns (49 c) | 18.1 ns (49 c) | 19.3 ns (52 c) | 18.2 ns (49.1 c) | Direct unaligned vector pointer writes |
| **OUCH Cancel Order (Scalar)** | 14.4 ns (39 c) | 16.3 ns (44 c) | 17.4 ns (47 c) | 17.4 ns (47 c) | 16.5 ns (44.5 c) | Aligned pointer stores |
| **OUCH Cancel Order (SIMD)** | 14.4 ns (39 c) | 16.3 ns (44 c) | 17.4 ns (47 c) | 17.4 ns (47 c) | 16.5 ns (44.6 c) | Direct unaligned vector pointer writes |
| **Alpha OFI Evaluation** | 20.7 ns (56 c) | 23.3 ns (63 c) | 23.7 ns (64 c) | 24.8 ns (67 c) | 23.6 ns (63.7 c) | Cont-Kukanov-Stoikov formulation |
| **SoupBinTCP 3.00 Framing** | 14.4 ns (39 c) | 17.0 ns (46 c) | 17.4 ns (47 c) | 18.1 ns (49 c) | 17.1 ns (46.3 c) | In-place byte copy & length prefix |
| **SPSC Disruptor Queue IPC** | **1.41 ns / op** | **1.41 ns / op** | **1.41 ns / op** | **1.41 ns / op** | **1.41 ns / op** | **707.34 Million ops/sec** |

---

## Real Tape Tick-to-Trade (T2T) Verification

Evaluated against the official binary exchange tape (`07302019.NASDAQ_ITCH50`, 8,661,679,413 bytes):

* **Evaluated ITCH Messages**: 10,000,000 messages processed in 7.080 seconds (1.41M msgs/sec sustained single-thread).
* **Trade Signals Dispatched**: 677,093 total orders (338,827 EnterOrder 'O' + 338,266 CancelOrder 'X').

```text
COMPLETE TICK-TO-TRADE (T2T) LATENCY METRICS:
-------------------------------------------------
  Metric       | Cycles       | Time (ns)
---------------+--------------+------------------
  Min          |           78 |         28.89 ns
  p25          |          199 |         73.70 ns
  p50 (Median) |          250 |         92.59 ns
  p75          |          400 |        148.15 ns
  p90          |          648 |        240.00 ns
  p99          |        1,978 |        732.59 ns
  p99.9        |        9,634 |      3,568.15 ns
  p99.99       |      139,848 |     51,795.61 ns
  Max          |    3,989,392 |  1,477,554.11 ns
  Mean         |       470.61 |        174.30 ns
  StdDev       |     8,328.59 |      3,084.66 ns
-------------------------------------------------
```

### Cumulative Latency Distribution

* **66.72%** (451,770 orders) executed between 28.89 ns and 116.67 ns (78 to 315 cycles).
* **85.89%** cumulative orders executed under 204.82 ns (553 cycles).
* **93.35%** cumulative orders executed under 292.59 ns (790 cycles).

```text
=======================================================================================================================
 LATENCY DISTRIBUTION HISTOGRAM (Cycles / ns) - Live NASDAQ ITCH 5.0 Tape Replay
=======================================================================================================================
  Bin Range (Cycles)       | Bin Range (ns)            | Count       | Pct    | Distribution
---------------------------+---------------------------+-------------+--------+---------------------------------------------------
  [    78 c -    315 c)    | [  28.89 ns -  116.67 ns) |      451770 | 66.72% | ##################################################
  [   315 c -    553 c)    | [ 116.67 ns -  204.82 ns) |      129795 | 19.17% | ##############
  [   553 c -    790 c)    | [ 204.82 ns -  292.59 ns) |       50542 |  7.46% | #####
  [   790 c -   1028 c)    | [ 292.59 ns -  380.74 ns) |       20664 |  3.05% | ##
  [  1028 c -   1265 c)    | [ 380.74 ns -  468.52 ns) |        9450 |  1.40% | #
  [  1265 c -   1503 c)    | [ 468.52 ns -  556.67 ns) |        4512 |  0.67% | 
  [  1503 c -   1740 c)    | [ 556.67 ns -  644.45 ns) |        2345 |  0.35% | 
  [  1740 c -   1978 c)    | [ 644.45 ns -  732.59 ns) |        1240 |  0.18% | 
  [> 1978 c           ]    | [>732.59 ns             ] |        6775 |  1.00% | (Tail > p99)
---------------------------+---------------------------+-------------+--------+---------------------------------------------------
  Total Samples: 677093       Cumulative Coverage: 100.00%
```

---

## Multi-Core Pipelined Engine Verification

Running the 3-core isolated pipeline architecture on pinned hardware threads (`dem_pipeline`):

* **Ingress Core (Core 1)**: ITCH 5.0 raw frame parsing, pushing `MarketEvent` instances into Lock-Free Ring 1.
* **Alpha / LOB Core (Core 2)**: Order book matching, Cont-Stoikov OFI calculation, order generation, pushing `OuchFrameBuffer` into Ring 2.
* **Egress Core (Core 3)**: Frame serialization and network transmission drain.

```text
  +=============================================================================+
  |                  P I P E L I N E   R E S U L T S                            |
  +=============================================================================+
  Total ITCH Messages : 10,000,000
  Parsed Order Events : 8,951,683
  Processed Bytes     : 318,991,499 (304.21 MB)
  Pipeline Duration   : 6.446 s
  Msg Throughput      : 1.55 M msgs/sec
  Event Throughput    : 1.39 M events/sec
  I/O Throughput      : 47.19 MB/sec
  +--------------------------- ALPHA & ORDER EGRESS ----------------------------+
  Alpha Decisions     : 677,093
  OUCH EnterOrder (O) : 338,827
  OUCH CancelOrder (X): 338,266
  Dispatched Frames   : 677,093
  +=============================================================================+
```

---

## Competitive Architecture Hierarchy

```text
+---------------------------------------------------------------------------------------------------+
| Architecture Tier         | Implementation Stack          | Software Core T2T Latency | Throughput        |
+---------------------------------------------------------------------------------------------------+
| Tier 0: Custom Silicon    | FPGA / ASIC (SystemVerilog)   | 25 ns - 70 ns             | 50M - 150M msgs/s |
| Tier 1: DEM (This Engine) | Bare-Metal Rust + AVX-512     | 92.59 ns (Median)         | 1.55M msgs/s (Pipe|
|                           | Pinned SPSC + HugePages       | 732.59 ns (p99)           | 707M ops/s (IPC)  |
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
* Orders are injected with a deterministic simulated exchange transit latency.
* Orders maintain strict FIFO queue priority behind existing market depth.
* Fills only occur when subsequent ITCH trade executions (`ExecutedOrder` 'E', `ExecutedWithPrice` 'C') deplete the volume ahead in the queue.

---

## Workspace Architecture

```text
Apex-Wire/
├── aw-core/        # Cacheline alignment (#[repr(align(64))]), HugePages, watchdogs, budget guards
├── aw-disruptor/   # Lock-free SPSC ring buffers with cacheline isolation (707M ops/s)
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
RUSTFLAGS="-C target-cpu=native" cargo build --release --workspace
```

### 2. Run the Full Sub-System Microbenchmarks & Live Tape T2T Benchmark
```bash
RUSTFLAGS="-C target-cpu=native" cargo run --release -p dem-core --bin dem_bench -- data/07302019.NASDAQ_ITCH50 10000000
```

### 3. Run the 3-Core Pipelined Execution Engine
```bash
RUSTFLAGS="-C target-cpu=native" cargo run --release -p dem-core --bin dem_pipeline -- --file data/07302019.NASDAQ_ITCH50 --max-msgs 10000000
```

### 4. Run the Full-Day Deterministic Queue Simulation & PnL Engine (282M Messages)
```bash
RUSTFLAGS="-C target-cpu=native" cargo run --release -p dem-core --bin dem_backtest -- --file data/07302019.NASDAQ_ITCH50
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
```
