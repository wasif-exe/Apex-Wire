#!/usr/bin/env bash
set -e

echo "================================================================================"
echo " DEM (DEUS EX MACHINA) - PROFILE-GUIDED OPTIMIZATION (PGO) BUILD PIPELINE"
echo " Target: Intel Xeon Platinum 8481C (Sapphire Rapids @ 2.70 GHz, AVX-512)"
echo "================================================================================"

LLVM_PROFDATA=$(find $(rustc --print sysroot) -name "llvm-profdata" | head -n 1)
if [ -z "${LLVM_PROFDATA}" ]; then
  echo "[ERROR] llvm-profdata not found. Install via 'rustup component add llvm-tools-preview'"
  exit 1
fi

PGO_DATA_DIR="/tmp/pgo-data"
rm -rf "${PGO_DATA_DIR}"
mkdir -p "${PGO_DATA_DIR}"

echo "[Step 1/4] Compiling instrumentation binary with -Cprofile-generate..."
RUSTFLAGS="-Cprofile-generate=${PGO_DATA_DIR} -Cembed-bitcode=yes -Ctarget-cpu=native -Copt-level=3" \
  cargo build --release --bin dem_engine --bin dem_bench

echo "[Step 2/4] Profiling against 10,000,000 live NASDAQ ITCH 5.0 messages..."
./target/release/dem_bench data/07302019.NASDAQ_ITCH50 10000000

echo "[Step 3/4] Merging profiling data with llvm-profdata..."
"${LLVM_PROFDATA}" merge -o "${PGO_DATA_DIR}/merged.profdata" "${PGO_DATA_DIR}"/*.profraw

echo "[Step 4/4] Compiling optimized release binary with -Cprofile-use and native vectorization..."
RUSTFLAGS="-Cprofile-use=${PGO_DATA_DIR}/merged.profdata -Cembed-bitcode=yes -Ctarget-cpu=native -Copt-level=3" \
  cargo build --release --bin dem_engine --bin dem_bench --bin dem_pipeline --bin dem_backtest

echo "================================================================================"
echo " PGO Build Complete! Running verification benchmark on PGO-optimized binary:"
echo "================================================================================"
./target/release/dem_bench data/07302019.NASDAQ_ITCH50 10000000
