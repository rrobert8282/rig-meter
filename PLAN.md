# Plan: complete the physical and agent metrics

Written before building. Each phase is one or more commits, pushed when its checks pass. README.md stays the design
document: each phase updates it, so this file can go once everything is merged.

## Rules

- **Less is more.** Reuse a table, page or thread before adding one. No new crate: only more `windows-sys` features.
- **One new thread at most.** Everything slow (event log, Wi-Fi, WSL disk, smart plug) shares one "background" thread.
- **Nothing hidden costs CPU.** Only the visible page is built, as today.
- **A missing source is not an error.** No Wi-Fi, no plug, no NVIDIA GPU: its values are absent, the rest works.

## Phases

### 1. Timeline: what happened, and when

- New page **Timeline** listing the `events` table, newest first (alerts are stored today but never shown).
- Background thread reads the Windows event log once a minute (`EvtQuery`, only these events): hardware errors (WHEA),
  unexpected shutdowns (Kernel-Power 41), sleep and wake (Kernel-Power 42, Power-Troubleshooter 1), app crashes and
  hangs (Application Error 1000, Application Hang 1002).
- Position: the last event's time, in `source_offsets` like the logs, saved in one transaction with the events.
  The first run looks back 7 days.
- Alerts also show as Windows notifications, with `Shell_NotifyIconW`: Windows 10 and 11 show it as a toast, and it
  needs no WinRT crate or app registration. A switch on the Settings page turns them off.

### 2. Hardware: drives, GPU, WSL disk, Wi-Fi

- **Drive health** from LibreHardwareMonitor: NVMe life left, spare blocks, data written. Alerts: a drive over its
  *own* warning temperature (LHM reports it per drive), and spare blocks at or under the drive's own threshold.
- **GPU** from NVML: memory clock, power limit, and why the clock is held back (power, heat).
- **WSL disk:** size of each distro's `.vhdx`, found through the registry (`HKCU\...\Lxss`). A file size read doesn't
  wake WSL.
- **Wi-Fi** (`wlanapi`): signal, link speed, channel and network name, on the Network page, only while connected.
  The development PC is on Ethernet, so only "not connected" can be checked now; connected is tested later.

### 3. Agents: more from the logs already read

- Migration: `thinking` on `usage_records`, and a `tool_calls` table (call id, request, failed). Ids make a re-read
  or a resumed session count nothing twice. Claude's offsets are reset once so old transcripts fill the new columns.
- **Context size** per session: input + cache of its latest request.
- **Last 5 hours and 7 days:** tokens and rate. The logs don't hold the plan's limit, so no "% left".
- **Breakdown** by session, model or project: one table with a grouping switch, not three.
- **Tool calls and failures** per row; **thinking** as a share of output.
- **API-equivalent cost** from an editable `[prices]` table in the config. A model without a price shows no cost.

### 4. Connect both halves

- **Energy per local run:** average GPU power while a Qwen or opencode run worked × its time, stored once per run as
  `gpu_wh`. Computed in maintenance from the raw rows (kept 2 days). Qwen already logs `seconds`; opencode-mcp gets
  the same field. Calls queue for the one GPU, so a run starts no earlier than the previous one ended.
- Shown as Wh, cost and tokens per Wh. It's the whole GPU's energy, idle draw included, and labelled so.
- **Agent activity on the charts:** Claude's working time shaded on the CPU chart, local model runs on the GPU chart.

### 5. Smart plug and weekly summary

- `[power] plug_url`: one parser for Shelly and Tasmota JSON. When it answers, its watts replace the estimate in
  `power.system`, so energy and cost follow without other changes, and labels say "measured".
- **This week against last week** at the top of the Timeline: energy and cost, peak CPU and GPU temperature, median
  download and packet loss, Claude and local tokens.

### 6. The floor

Make it smaller until it can't be, and write down the proof. For every number below: list what it is made of, try each
cut that could matter, record the result, and stop only when what's left is either required by a feature or every
remaining cut was tried and gained under 1 %. Cuts that cost a feature or readability are recorded, not taken.

| What | Today | How it's measured |
|---|---|---|
| Release `.exe` | 15.30 MB | `ls -l` after `cargo build --release` |
| Memory, after hours open | 51 MB private, 60 MB working set | `Get-Process rig-meter` |
| CPU | to measure | process CPU time over 10 minutes, Overview open |
| Database growth | raw 23 MB (2 days); minute rows 44 bytes each | `dbstat` on a copy |
| Test build (`cargo test -p rig-core`) | 600 MB, 24 s from clean | `du` on an empty target folder |
| Test program | 32.9 MB | one `.exe` |

Already visible, to be tried first:

- Minute rollups are kept 90 days but the longest chart is 30 days and the data-used chart 31. With 92 metrics and the
  PC always on that's heading for about 500 MB; 32 days is about 185 MB before storing anything smarter.
- Some metrics are stored and never read back from the database. Storing only what a page reads shrinks every table.
- `min` and `max` of rollups, and the whole hourly table, need a reader or should go.
- `opt-level`, unused crate features, and one SQLite connection per page (there are six).

#### Result

CPU is in million cycles a second (`QueryThreadCycleTime`; thread times move in 15.6 ms steps, too coarse here). At
the development PC's 3.7 GHz, 37 M is 1 % of one core.

| What | Before | After | What's left is |
|---|---|---|---|
| Release `.exe` | 15.79 MB | 9.13 MB | an empty Slint window 4.46, HTTPS 0.34, SQLite and Diesel 1.06, the rest is this app and Slint's widgets |
| Disk writes | 238 KB/s (20 GB a day) | 3 KB/s | one transaction a minute, log offsets, speed tests |
| Database, 32 days | heading for 500 MB | 17 MB | 18 metrics × 1 row a minute × 21 bytes |
| Collector thread | 26 M a second | 15.3 M a second | processes 4.3 (every 5 s), CPU/memory/network 4.3, LibreHardwareMonitor 3.4, GPU 1.9, disks 0.6 |
| Drawing, minimised | 11.1 M a second | 0.5 M a second | checking alerts |
| Drawing, Overview open | 3.5 ms a second | 3.8 ms a second | Slint repainting 62 % of the window (`examples/bench.rs`) |
| Memory, private | 42 MB | 40 MB | NVIDIA's library 19, the window about 5, the rest collectors and SQLite |
| Test build from clean | 611 MB, 24 s | 364 MB, 19 s | `windows-sys` 71, Diesel 38, `syn` 33, the tests |
| Test program | 31.8 MB | 22.3 MB | Rust's own function names, for backtraces |
| Crates under `rig-core` | 102 | 86 | |

What was cut:

- **Storage:** raw 5-second rows, hourly rows, `min` and `max`, and 74 of 92 stored metrics had no reader.
- **`sysinfo`:** replaced by about 100 lines of direct Windows calls. Network adapters cost 3.5 M cycles instead of
  8.8 M, processes 21 M instead of 53 M, and three more large crates went with it. It also fixed a wrong number: "page
  file used" was an estimate (committed minus RAM: 8.4 GB) where Windows reports 1.1 GB. CPU load reads 0.7 points lower
  than before on average.
- **Word dictionaries** for six Asian scripts, 3 MB, which Slint brings for finding line ends: emptied in
  `vendor/icu_segmenter_data`. Such text still draws and wraps, only not always between words.
- **`opt-level = "s"`:** 3.6 MB smaller, and pages draw as fast as before.

Tried or measured, and not taken:

| Cut | Would save | Why not |
|---|---|---|
| `opt-level = "z"` | 1 MB | draws 60 % slower; `"z"` with `"s"` for the drawing crates is still 25 % slower |
| SVG, JPEG and WebP decoders | at most 1 MB | Slint's own widgets embed SVGs and don't compile without them |
| Values stored as whole thousandths | 4 MB of 17 | every query would have to scale them back |
| Time before metric in the key | nothing | 17.6 MB and slower charts |
| One SQLite connection instead of one per page | 0.1–0.2 MB each | pages would share state for 1 % of the memory |
| File sizes from the folder listing for agent logs | part of 5.4 M cycles | Windows updates those late for open files |
| Function names in the test program | 9 MB | backtraces would be unreadable |

## Left out

- **Battery:** nothing to test it on.
- **Public IP:** not part of what was agreed, and it would need another outside request.

## Definition of done, per phase

`cargo fmt`, `cargo clippy` without warnings, `cargo test -p rig-core`, the changed pages looked at with
`examples/snapshot.rs`, README updated, then commit and push.
