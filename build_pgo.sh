#!/bin/bash
set -euo pipefail

echo "=== Building DEM with Profile-Guided Optimization (PGO) ==="

rm -rf /tmp/pgo-data
mkdir -p /tmp/pgo-data

RUSTFLAGS="-C profile-generate=/tmp/pgo-data -C target-cpu=native -C opt-level=3 -C lto=fat -C codegen-units=1" \
cargo build --release --bin dem_engine --bin dem_pipeline

echo "Running profiling phase on NASDAQ ITCH tape..."
./target/release/dem_engine --file data/07302019.NASDAQ_ITCH50 --max-msgs 5000000 > /dev/null

llvm-profdata merge -o /tmp/pgo-data/merged.profdata /tmp/pgo-data

echo "Compiling optimized production binaries using profile data..."
RUSTFLAGS="-C profile-use=/tmp/pgo-data/merged.profdata -C target-cpu=native -C opt-level=3 -C lto=fat -C codegen-units=1" \
cargo build --release --bin dem_engine --bin dem_pipeline --bin dem_bench --bin dem_backtest --bin dem_live

echo "Profile-Guided Optimization complete. Binaries are at peak physical performance."
