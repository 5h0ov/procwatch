# Accuracy checks

procwatch's numbers must match what Windows itself reports. These checks run on a real machine.

## Per-process CPU, memory, disk

`cargo run --release -p procwatch-platform --example accuracy -- 20`

Samples procwatch and Windows' own performance counters (`\Process(*)\...`, the ones Task Manager and
perfmon use) at the same two instants, then compares every process present in both.

Result on a 12-thread Intel laptop (2026-10-26, ~500 processes, busy):

| Metric | Result |
|---|---|
| CPU % (135 processes, 20 s) | mean difference 0.001 points, worst 0.039 points |
| Memory (private working set) | median difference 0.00%, worst 4.0% (memory changing between the two reads) |
| Disk read / write | no process differs by more than 1 KB/s |

Note: an earlier unaligned run (PowerShell's `Get-Counter` started ~2.5 s before procwatch's window)
showed differences of ~1 point for bursty processes. Those came from the windows not matching, not from
procwatch; always compare over identical instants.

### CPU % and Task Manager

procwatch shows **how much of the time** the processor was busy: an app that kept one of 12 logical
processors busy the whole time reads 8.3%. That is Windows' own `% Processor Time`.

Task Manager can show another figure, for one or more of these reasons:

- **It may count speed too.** Many versions of Windows' Task Manager use "processor utility", which
  is scaled by clock speed. It reads higher than procwatch while the processor is boosting, and lower
  while it runs below its base speed (saving power, or hot). Newer Windows 11 versions use time on the
  Processes page and offer the old figure as a **CPU Utility** column.
- **It may group differently.** procwatch's "By app" adds up an app's processes. Compare one process
  by its PID, on Task Manager's Details page.
- **The moments differ.** Each app averages over its own second or so, and CPU use jumps around.

## GPU

NVIDIA power, clocks and temperature match `nvidia-smi` exactly (e.g. 7.40 W / 1755 MHz on a laptop GPU).
GPU utilisation comes from the same `GPU Engine` counters Task Manager uses.

## Power

CPU package, cores and iGPU watts are Windows' RAPL "Energy Meter" counters (measured). Per-process
watts are an estimate (package power split by CPU cycles) and labelled "Est." everywhere.

## Network per process

`cargo run --release -p procwatch-platform --example net_check` (from an administrator terminal)

Windows keeps no per-process network counter. procwatch listens to the kernel's own network events
(ETW provider Microsoft-Windows-Kernel-Network), as Task Manager's Network column does, and adds up
the bytes in each TCP and UDP send and receive event (IPv4 and IPv6) by process. Retransmits and the
"copied data" events are not counted: they repeat bytes already counted. The figures are payload
bytes, so they read a little below a network card's counters, which also count headers and traffic
no process owns.

Administrator only: a kernel trace session shows every process's activity system-wide, so Windows
lets only administrators start one. Without administrator rights the Network column is offered
disabled ("needs administrator") with a restart button, and `pw` leaves network out of its rows.
