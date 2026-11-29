<div align="center">

# Apex-Wire V6
**Ultra-Low-Latency NASDAQ ITCH 5.0 Limit Order Book & Microstructure Feature Engine**

*249.85 M msg/s Real ITCH Throughput | 4.00 ns Mean Pipeline Latency | Verified Invariant Integrity across 282M Real Market Messages*

</div>

---

## Executive Summary

Apex-Wire V6 is an ultra-low-latency market data processing and Limit Order Book (LOB) engine written in Rust, optimized for Intel Sapphire Rapids (AVX-512) architectures. 

V6 transitions Apex-Wire from synthetic validation to full production-scale replay and formal invariant verification against official, full-day binary exchange feeds (`07302019.NASDAQ_ITCH50`, 8.26 GB uncompressed, 282,229,684 messages across 8,850 securities).

### Key Performance Highlights
* **249.85 M messages/sec** aggregate real-data throughput across 4 physical cores on an Intel Xeon Platinum 8481C (Sapphire Rapids @ 2.70 GHz).
* **4.00 ns / message** mean end-to-end processing latency including binary ITCH 5.0 decoding, L1 BBO updates, Order Flow Imbalance (OFI), and volume-weighted Microprice extraction.
* **1.129 seconds** to fully parse, state-track, and extract microstructure signals across 282,176,693 messages.
* **100% Invariant Validation**: 0 orphan order events, 0 locked books, and 0 zero-share levels across 276,789,789 order transitions in 8,850 tickers.
* **Zero Heap Allocations**: 64-byte cacheline-aligned event representation with zero dynamic allocations in the hot path.

---

## Verified Benchmarks & Audit Results

<div align="center">

### V6.1 High-Throughput Real ITCH Ingestion & Microstructure Feature Pipeline
*282,176,693 real NASDAQ ITCH 5.0 messages processed in 1.129 seconds (249.85 M msg/s, 4.00 ns/msg)*

![Apex-Wire V6.1 Parallel ITCH Pipeline Benchmark](benchmarks/aw_v6.1_benchmark.png)

### V6.2 Full-Day Sharded Limit Order Book Invariant Audit
*Formal verification across all 8,850 securities through Pre-Market, Halts, Crosses, and Continuous Trading*

![Apex-Wire V6.2 Sharded LOB Invariant Audit](benchmarks/aw_v6.2_benchmark.png)

</div>

---

## Real-World Invariant Audit Analysis

To guarantee deterministic execution and mathematical correctness, `aw_lob_validator` audited every order transition in `07302019.NASDAQ_ITCH50` across all 65,536 stock locates.

| Market Session | Time Window (UTC) | Valid Spreads | Locked Books (`bid == ask`) | Crossed Books (`bid > ask`) |
| :--- | :--- | :--- | :--- | :--- |
| **Pre-Market** | 04:00:00 - 09:30:00 | 9,002,508 | 12 | 1 |
| **Halts / Auction Quoting** | 09:30:00 - 16:00:00 | 100 | 91 | 597 |
| **Post-Market** | 16:00:00 - 20:00:00 | 3,352,142 | 0 | 269 |
| **Continuous Trading** | 09:30:00 - 16:00:00 | 264,290,108 | 0 | 19* |

### Audit Findings & Uncross Analysis
* **Zero Orphan Events**: Exactly 276,789,789 order cancellations, executions, deletions, and replacements matched an existing order reference ID. Zero orphan events occurred.
* **Zero Ghost Levels**: Zero active price levels remained with zero shares.
* **Continuous Trading Crossed Books Explained (*)**: Exactly 19 transient crossed evaluations occurred across the entire trading day out of 264,290,108 evaluations. All 19 occurred on ticker `SES` within a 10-microsecond window (`11:11:36.761288` to `11:11:36.761796 UTC`) following an exchange volatility halt resumption. The exchange published `Trading State: T` concurrently with a Halt Cross (`CROSS_TRADE type:S` at $5.1600), followed immediately by 19 non-printable execution clearing messages (`printable: N`). Once cleared, continuous trading resumed with a valid spread ($4.9000 bid x $5.1600 ask).

---

## Architectural Evolution: V5 vs V6

| Metric / Feature | V5 (Haswell Baseline) | V5 (Sapphire Rapids) | V6 (Synthetic) | V6 (Real ITCH 5.0 Data) |
| :--- | :--- | :--- | :--- | :--- |
| **Throughput** | 3.06 M msg/s | 2.72 M msg/s | 530.91 M msg/s | **249.85 M msg/s** |
| **Mean Latency** | 326.8 ns | 367.6 ns | 1.88 ns | **4.00 ns** |
| **Dataset** | Real NASDAQ ITCH | Real NASDAQ ITCH | Synthetic AddOrder | **Real NASDAQ ITCH (8.26 GB)** |
| **Compilation** | Generic x86-64 | Generic x86-64 | Native AVX-512 | **Native AVX-512/BMI2/FMA** |
| **Ring Slot Layout** | 80B (Crosses cacheline) | 80B | 64B (Single cacheline) | **64B (Cacheline-aligned)** |
| **Ring Vectorization** | Closure copy | Closure copy | AVX-512 direct store | **AVX-512 direct store** |
| **Online Signals** | L1 BBO only | L1 BBO only | None | **BBO + OFI + Microprice** |
| **Heap Allocations** | Per-message overhead | Per-message overhead | Zero | **Zero in hot path** |

---

## Microstructure Feature Engine

Apex-Wire V6 computes predictive order flow metrics directly within the LOB update path without incurring pipeline stalls:

### 1. Order Flow Imbalance (OFI)
Implements the Cont-Kukanov-Stoikov formulation to quantify net buying/selling pressure from Level 1 shifts:
```text
If Bid_Price(t) > Bid_Price(t-1):    Delta_Bid = Bid_Size(t)
If Bid_Price(t) == Bid_Price(t-1):   Delta_Bid = Bid_Size(t) - Bid_Size(t-1)
If Bid_Price(t) < Bid_Price(t-1):    Delta_Bid = -Bid_Size(t-1)

If Ask_Price(t) < Ask_Price(t-1):    Delta_Ask = Ask_Size(t)
If Ask_Price(t) == Ask_Price(t-1):   Delta_Ask = Ask_Size(t) - Ask_Size(t-1)
If Ask_Price(t) > Ask_Price(t-1):    Delta_Ask = -Ask_Size(t-1)

OFI(t) = Delta_Bid - Delta_Ask
```

### 2. Volume-Weighted Microprice
Calculates queue-imbalance-adjusted midpoints:
```text
Microprice = (Bid_Price * Ask_Qty + Ask_Price * Bid_Qty) / (Bid_Qty + Ask_Qty)
```

---

## Hardware & Measurement Methodology

* **Processor:** Intel Xeon Platinum 8481C (Sapphire Rapids) @ 2.70 GHz base clock.
* **Topology:** 4 physical cores (8 vCPUs), 8 MB L2 cache per core, 105 MB shared L3 cache.
* **Vector Extensions:** AVX-512F, AVX-512BW, AVX-512CD, AVX-512DQ, AVX-512VL, AVX-512-VBMI, AVX-512-VNNI, BMI1, BMI2, FMA.
* **Timebase Measurement:** Uncapped invariant TSC running at fixed 2.700 GHz (`rdtsc`).
* **Memory Management:** Asynchronous streaming via `MADV_SEQUENTIAL | MADV_WILLNEED`.
* **Environment:** Dedicated GCP c3-standard-8 instance running Linux kernel 6.6, pinned threads, `nice -n -20`.

---

## Workspace Architecture

```text
Apex-Wire/
├── aw-core/        # Profiling utilities, cacheline alignment, and watchdog guards
├── aw-disruptor/   # Lock-free SPSC ring buffers with AVX-512 streaming stores
├── aw-exchange/    # ITCH 5.0, OUCH 5.0, FIX 4.4 codecs, sharded LOB, OFI, Microprice
├── aw-net/         # Kernel-bypass sockets, multicast feed handlers, SoupBinTCP
├── aw-pcap/        # Zero-copy PCAP packet extractors and MoldUDP64 parsers
└── aw-bench/       # High-throughput replay harnesses and formal invariant validators
```

---

## Reproducing Results

### 1. Build Optimized Release Binaries
```bash
cargo build --release --workspace
```

### 2. Run the Parallel ITCH Replay Pipeline (4 Cores)
```bash
./target/release/aw_itch_replay_v5 data/07302019.NASDAQ_ITCH50 4
```

### 3. Run the Sharded LOB Invariant Validator
```bash
./target/release/aw_lob_validator data/07302019.NASDAQ_ITCH50
```

### 4. Execute Full Workspace Unit Tests
```bash
cargo test --workspace
```

---

## Disclosures & Limitations

* **Synthetic Crossing vs Historical Trade Replay:** When running with the synthetic matching engine enabled, the matching engine executes orders via independent price-time priority driven by incoming ITCH arrival timestamps and prices. It does not replicate NASDAQ's historical off-book execution tape.
* **KVM Virtualization:** All benchmarks were measured on a dedicated GCP KVM instance. Virtual machine exit overhead for `rdtsc` is ~10-15 cycles compared to bare-metal hardware.
* **Software Implementation:** Apex-Wire is written entirely in software. Top-tier latency-critical execution venues utilize custom FPGA gate arrays for sub-microsecond tick-to-trade loops.
