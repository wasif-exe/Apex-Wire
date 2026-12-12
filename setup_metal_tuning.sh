#!/bin/bash
set -euo pipefail

echo "=== DEM Bare-Metal Low-Latency Environment Setup ==="

if [ "$EUID" -ne 0 ]; then
  echo "Must run as root to configure kernel and PCIe parameters"
  exit 1
fi

echo 1024 > /proc/sys/vm/nr_hugepages
echo 0 > /proc/sys/vm/swappiness
echo 0 > /proc/sys/vm/stat_interval
echo 1 > /proc/sys/vm/compact_memory

echo 50 > /proc/sys/net/core/busy_poll
echo 50 > /proc/sys/net/core/busy_read
echo 33554432 > /proc/sys/net/core/rmem_max
echo 33554432 > /proc/sys/net/core/wmem_max
echo 33554432 > /proc/sys/net/core/rmem_default
echo 33554432 > /proc/sys/net/core/wmem_default
echo 1 > /proc/sys/net/ipv4/tcp_low_latency
echo 0 > /proc/sys/net/ipv4/tcp_sack
echo 0 > /proc/sys/net/ipv4/tcp_timestamps

for cpu in /sys/devices/system/cpu/cpu*/cpufreq; do
  if [ -d "$cpu" ]; then
    echo "performance" > "$cpu/scaling_governor" 2>/dev/null || true
  fi
done

if [ -f /sys/module/intel_idle/parameters/max_cstate ]; then
  echo 0 > /sys/module/intel_idle/parameters/max_cstate
fi

echo performance > /sys/module/pcie_aspm/parameters/policy 2>/dev/null || true

for irq in /proc/irq/*/smp_affinity; do
  echo 1 > "$irq" 2>/dev/null || true
done

echo "System hardware parameters locked to zero-jitter mode."
