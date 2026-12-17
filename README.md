# rig-meter

A small Windows desktop app, written in Rust, that watches your PC: CPU, GPU, memory, storage, network speed and
quality, power use and cost, temperatures, and the tokens your coding agents spend (Claude Code, opencode and a local
model). It answers, at a glance:

1. Is the machine healthy right now? (load, temperatures, free space, throttling)
2. How fast and how stable is the internet connection, and has it been getting worse?
3. How much power does the PC draw, and what does that cost per day / month?
4. What happened at a given time? (history of every metric, top processes)
5. How many tokens did the agents spend, and did delegating to a local model pay off?

Everything stays on your PC in one SQLite file. The only internet traffic it creates is ping and the scheduled speed
test, both configurable and both can be turned off.

Feedback and bug reports are welcome: open an issue. It has been used on one PC so far (AMD CPU, NVIDIA GPU, Windows 11
with WSL), so reports from Intel CPUs, AMD GPUs, laptops and Wi-Fi help the most.

## Getting started

1. Download `rig-meter.exe` from [Releases](https://github.com/rrobert8282/rig-meter/releases), put it where you like and
   open it: there is no installer. Or [build it yourself](#building).
2. For CPU temperature, CPU power and fans, set up [LibreHardwareMonitor](#librehardwaremonitor-lhm). Everything else
   works without it.
3. Claude Code and opencode are found by themselves, on Windows or in WSL. Set your electricity price, internet plan and
   the rest in the [configuration](#configuration).

It runs a speed test every 2 hours, about 420 MB a day: set `speedtest_minutes = 0` on a metered connection.

**Windows may warn about an unknown publisher,** because the `.exe` isn't signed: "More info", then "Run anyway". GitHub
builds each release from the code in this repository, and you can check that your download is that file:

```bash
gh attestation verify rig-meter.exe --repo rrobert8282/rig-meter   # with GitHub's command line tool
```

or compare `Get-FileHash rig-meter.exe` in PowerShell with the release's `.sha256` file.

**To update,** close the app and replace the `.exe`. Your history and settings are in `%APPDATA%\rig-meter`, so they stay.
**To remove it,** switch off "Launch on startup" on the Settings page, then delete the `.exe` and that folder.

## Metrics

Tier 1 is the first version; tier 2 comes later. "LHM" means the value comes from LibreHardwareMonitor (see
[Data sources](#data-sources)).

### Tier 1

| Area | Metric | Unit | Source | Sampled |
|---|---|---|---|---|
| CPU | Total and per-core load | % | Windows API | 1 s |
| CPU | Clock speed of the fastest core (Windows only reports the base clock) | MHz | LHM | 1 s |
| CPU | Package temperature | °C | LHM | 1 s |
| CPU | Package power | W | LHM | 1 s |
| CPU | Thermal throttling (Tctl within 2 °C of the 95 °C limit; AMD has no throttle sensor) | flag | LHM | 1 s |
| GPU | Load, VRAM used / total | %, MB | NVML (NVIDIA) or LHM | 1 s |
| GPU | Temperature, power, core clock, fan | °C, W, MHz, % | NVML or LHM | 1 s |
| GPU | Memory clock, power limit, what holds the clock back (power or heat) | MHz, W | NVML | 1 s |
| Memory | Used, available, committed, pagefile | MB | Windows API | 1 s |
| Memory | WSL (`VmmemWSL`, a protected process that can't be opened, but is in Windows' process list) | MB | Windows API | 5 s |
| Storage | Free space per drive | GB, % | Windows API | 60 s |
| Storage | Read / write throughput, active time | MB/s, % | Windows PDH counters | 1 s |
| Storage | NVMe life left, spare blocks, data written, temperature against the drive's own limit | %, TB, °C | LHM | 1 s |
| Storage | Size of each WSL distro's `.vhdx` and its growth | GB | file size, found through the registry | 60 s |
| Network | Wi-Fi network, signal, channel, link speed | %, Mbit/s | Windows WLAN API | 5 s |
| Network | Download / upload throughput per interface | Mbit/s | Windows API | 1 s |
| Network | Data used per day / month | GB | sum of the above | — |
| Network | Latency to gateway and to internet host, jitter, packet loss | ms, % | ICMP ping | 5 s |
| Network | Speed test: download, upload, loaded latency | Mbit/s, ms | Cloudflare speed endpoints | every 2 h + on demand |
| Power | System power: a smart plug, or CPU W + GPU W + baseline as an estimate | W | plug, LHM, NVML, config | 1 s (plug 5 s) |
| Power | Energy and cost per day / month | kWh, currency | integrated from the above | — |
| Thermals | Every temperature sensor, every fan | °C, RPM | LHM | 1 s |
| System | Uptime, process count | | Windows API | 60 s, 5 s |
| System | Top 10 processes by CPU and by memory, grouped by name | %, MB | Windows API | 5 s, stored every 60 s |
| Events | Hardware errors, unexpected shutdowns, sleep and wake, app crashes and hangs | | Windows event log | 60 s |
| Agents | Claude Code, Qwen and opencode token usage | tokens | log files (including opencode's sandboxed runs), opencode's database ([Agents](#agents-token-meter)) | 5 s |

### Tier 2

- Battery charge, charge/discharge rate and wear, if this is ever run on a laptop.
- Public IP changes.

## Data sources

### NVML (NVIDIA GPUs)

Through `nvml-wrapper`, which loads `nvml.dll` from the NVIDIA driver. Gives exact GPU power draw without admin
rights. On AMD or Intel GPUs, or when NVML fails to load, GPU values come from LHM instead.

### LibreHardwareMonitor (LHM)

Windows doesn't expose CPU temperature, CPU power or fan speeds to normal programs; reading them needs a kernel
driver. Instead of shipping one, rig-meter reads [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor):

1. Install it, run it at login as administrator, and enable *Options → Remote Web Server* (port 8085).
2. rig-meter polls `http://localhost:8085/data.json` and flattens its sensor tree into metric keys such as
   `cpu.package.temp` and `fan.cpu.rpm`.

What the JSON looks like (checked in phase 0, saved as `core/tests/fixtures/lhm.json`):

- A tree of nodes with `Text`, `Children`, and on leaves `SensorId` (stable, e.g. `/amdcpu/0/power/0`), `Type`
  (`Power`, `Temperature`, `Fan`, `Load`, …) and `Value`.
- `Value` is formatted text with its unit (`"41.2 W"`, `"1430 RPM"`), so the number is parsed from the front.
- Mapping uses `SensorId`, never `Text`: names repeat (`D3D Copy` six times) and differ between vendors.
- The Ryzen iGPU reports its own power, but it's already inside CPU package power: don't add it twice.
- NVMe drives report their own limits next to the readings: `temperature/10` is the warning temperature, `level/101`
  the fewest spare blocks. Life left is `level/20`, spare blocks `level/100`, data written `data/22`.

How the tree becomes metrics (`collectors/lhm.rs`, phase 4):

- Polled every second, like the other live values (LHM itself updates once a second), so every live chart covers
  the same 10 minutes. A failed request waits 10 seconds before the next try.
- CPU (`/amdcpu/0` or `/intelcpu/0`): `power/0` is package power on both vendors. Temperature is AMD's
  `temperature/2` (Tctl/Tdie) or `temperature/0` (Tctl, when the two differ); on Intel, whose package sensor has no
  fixed index, the hottest CPU sensor. Clock is the fastest core (every clock but `clock/0`, the bus).
- GPU, only when NVML isn't reading one: the first of `/gpu-nvidia/`, `/gpu-amd/`, `/gpu-intel…`. Load, temperature,
  power, clock are sensor 0 of their type; fan is the first control (%). Memory sensors are matched by name
  (`GPU Memory Used` / `GPU Memory Total`), the one exception to "never `Text`": their indices differ between NVIDIA
  and AMD. A GPU with under 4 GB is integrated, and its power is left out (it's inside the CPU package).
- Thermals: every `Temperature` and `Fan` sensor, keyed `temp.<hardware>.<index>` / `fan.<hardware>.<index>`
  (`temp.lpc-it8689e-0.2`), grouped under the top-level hardware's name (the board's for its sensor chip). DIMM
  sensors after 0 and NVMe sensors 10 and up are limits, not readings, and are skipped.

If LHM isn't running, its tiles show "LibreHardwareMonitor not running" with a link to these steps; everything else
keeps working.

### Windows APIs (`windows-sys` crate)

- **`NtQuerySystemInformation`** for CPU time per core, and for all processes with their CPU time and memory in one
  call. Performance counters give the same numbers for processes, but cost 2.5 times as much.
- **`GetIfTable2`** for the network adapters' byte counters. A filter driver's copies of an adapter are left out.
- **`GetPerformanceInfo`, `EnumPageFilesW`** for memory, commit charge and page files; **`GetDiskFreeSpaceExW`** for
  local drives.
- **PDH counters** for disk throughput and active time (`\PhysicalDisk(*)\...`).
- **`IcmpSendEcho`** for ping, which works without admin rights (raw sockets would need them; confirmed in phase 0).
  Its round-trip time has 1 ms resolution, so a LAN ping reads 0 ms: time the call with `Instant` instead.
  The gateway comes from the routing table (`GetBestRoute`).
  Targets: the default gateway (local network) and `1.1.1.1` (internet), both configurable. Jitter is the mean
  difference between consecutive round trips; loss is counted over the last 60 pings. Each target pings once every
  5 seconds (1-second timeout) as `ping.<target>.latency`, `.jitter` and `.loss`; a lost ping has no latency
  sample, so the chart doesn't draw it as 0 ms. A target that can't be resolved (offline, no gateway) counts as lost.

### Wi-Fi

`wlanapi`, every 5 seconds while the app runs. Recent Windows 11 versions answer "access denied" unless desktop apps
may use the location; the Network page then says so. Only "not connected" has been checked so far, on a
PC with Ethernet. Nothing is stored.

### WSL disks

Each distro is a key under `HKCU\Software\Microsoft\Windows\CurrentVersion\Lxss` with its name, folder and file name.
Reading the file's size doesn't wake WSL.

### Windows event log

Read once a minute with `EvtQuery`, without admin rights, one query over the System and Application logs: WHEA
warnings and errors, Kernel-Power 41 (stopped without shutting down) and 42 (sleep), Power-Troubleshooter 1 (wake),
Application Error 1000 and Application Hang 1002. The position, the last event's time in microseconds, is kept in
`source_offsets` and saved in one transaction with the events; the first read goes back 7 days. Windows compares
times more coarsely than it stores them, so events at or before the position are dropped in our code too.

### Speed test

Blocking HTTP with `ureq` against Cloudflare's speed endpoints (`speed.cloudflare.com/__down?bytes=N` and `__up`):
measures download, upload, and latency while loaded (bufferbloat). One run moves about 35 MB, so the default of every
2 hours is roughly 420 MB a day; change `speedtest_minutes` or set it to `0` to run only on demand. A scheduled test
is put off 10 minutes while the PC is already moving more than 5 Mbit/s (physical adapters), which would distort the
result; "Run now" on the Network page always runs.

- Latency is an empty request (`__down?bytes=0`) on a warm connection, less the time Cloudflare reports spending on
  it (`server-timing`); the median of 5. Loaded latency is the same probe on a second connection while the download
  runs. The first request of each connection (the TLS handshake) isn't counted; it names the data centre (the end
  of `cf-ray`, e.g. `LHR`).
- Download 25 MB, upload 10 MB, each timed from request to the end of the body.
- TLS is Windows' own (schannel, through `native-tls`) with the Windows certificate store: no crypto library to
  bundle.
- Results, failures included (with their error), go to `speed_tests`. After a restart the schedule continues from the
  last stored test, and never runs one in the first minute.

Data used per day is the stored throughput summed per local day. Virtual adapters (`vEthernet …`, loopback) are left out: their traffic also crosses a physical
one.

### Power estimate

`system W = CPU package W + GPU W + baseline_watts`, stored as `power.system`. The baseline (motherboard, RAM, drives,
fans, PSU losses) is a config value, default 40 W. The UI labels it "estimated". Without CPU power (LHM not running)
there's no estimate; a missing GPU value counts as 0 W.

**Smart plug:** with `plug_url` set to the status page of a Shelly (`http://<ip>/rpc/Switch.GetStatus?id=0`, or
`http://<ip>/meter/0` on the first generation) or Tasmota plug (`http://<ip>/cm?cmnd=Status%208`), the background
thread reads it every 5 seconds and its watts become `power.system`, labelled "measured". While it doesn't answer, the
estimate takes over. Only plug in the PC, or the rest counts too. Tested against sample replies, not a real plug yet.

Energy is the sum of the stored minutes. A sleeping or closed PC writes no rows, so gaps count nothing. Days are local days. Cost is energy ×
`price_per_kwh`, shown only when a price is set.

### Agents (token meter)

It only reads log files that already exist, on Windows or inside WSL, reached through `\\wsl.localhost\<distro>\...`.

Claude Code's and opencode's paths are empty in the config by default, and then looked for in the Windows home folder
and, once WSL runs, in the homes of the default distro (`agents/locate.rs`). The first one found is read; to read
another, set its path. The other two logs come from helpers (MCP servers that hand work to a local model) and are read
only when their path is set. Any helper that writes the same lines works.

#### Claude Code transcripts

`~/.claude/projects/<project-dir>/<session-id>.jsonl`, one JSON object per line.
`<project-dir>` is the working folder with `/` replaced by `-` (e.g. `-home-user-code-my-app`).
Subagents write their own files in `<project-dir>\<session-id>\subagents\agent-*.jsonl`, with `isSidechain: true` and the
parent's `sessionId`. The `memory/` and `<session-id>/tool-results/` folders are not transcripts: skip them.

Only lines with `"type": "assistant"` and a `message.usage` object count. Fields used:

| Field | Meaning |
|---|---|
| `timestamp` | ISO 8601, UTC |
| `sessionId` | the session |
| `cwd` | the project folder (more readable than the directory name) |
| `isSidechain` | `true` for subagent turns |
| `requestId` | one API request; **several lines can share it** (one per content block), so count each request once. Older lines lack it: `message.id` stands in |
| `message.model` | e.g. `claude-opus-5-5` |
| `message.usage.input_tokens` | uncached input |
| `message.usage.cache_creation_input_tokens` | input written to the prompt cache |
| `message.usage.cache_read_input_tokens` | input read from the prompt cache |
| `message.usage.output_tokens` | output, including thinking |
| `message.usage.output_tokens_details.thinking_tokens` | thinking share of the output (optional) |
| `message.content[]` of type `tool_use` | `id` of each tool called |

Lines with the model `<synthetic>` (errors and interruptions that never reached the API) are skipped. Of the `user` lines, only results of failed
tool calls count: `tool_result` blocks with `is_error: true`, matched to the call by `tool_use_id`. Every other line type (`attachment`, `file-history-*`, `api-request*`, …) is ignored. Unknown fields must be
ignored too: the format changes between Claude Code versions.

**Cost** is what the same requests would cost through the API, from the `[prices]` table in the config; a subscription
doesn't bill it. Cache writes count at the one-hour price, the only kind these transcripts have. Claude Haiku 5.5 has a
higher price for prompts over 100k tokens, which isn't modelled. Models without a price show no cost. The last 5 hours
and 7 days are shown because Claude's plans limit usage over those windows; the limits themselves aren't in the logs.

#### Qwen usage log

`qwen_usage` in the config, one line per call to the local model:

```json
{"ts": "2026-12-01T22:21:13", "project": "/home/user/code/my-app", "tool": "qwen_edit_file",
 "in_tokens": 1540, "out_tokens": 640, "attempts": 0, "seconds": 7.5, "status": "ok", "returned_chars": 260}
```

`ts` is local time without a zone. `status` is `ok`, `error` or `fail`. `returned_chars` is what Claude had to read back.

**Tokens saved (estimate),** computed as `in_tokens + out_tokens - returned_chars / 3.5`. That's the
tokens Qwen handled minus what Claude read of her answer. It ignores the instructions Claude wrote and the diffs Claude
reviewed, so it is an upper bound; the UI labels it that way.

**Energy of a run:** the GPU's average power over the last `seconds` before `ts`, stored in `run_energy`. The writer
keeps the last hour of GPU power in memory for this (`gpu_energy.rs`), so only runs that end while the app is open are
measured. Calls queue for the one GPU and `seconds` includes the wait, so a run
starts no earlier than the previous one ended. It's the whole card's draw, idle included, and the page says so. A run
with samples for less than half of it, or older lines without `seconds`, stays unmeasured.

The log has no id, so a record's key is `qwen:<ts>:<tool>:<in>:<out>:<returned>`; re-reading the file adds nothing.

#### opencode database

`~/.local/share/opencode/opencode.db`, opencode's own SQLite database (it has no
usage log). Each assistant row of the `message` table has JSON `data` with `modelID`, `path.cwd` (the project
folder), `time.created` (Unix ms) and `tokens` (`input`, `output`, `reasoning`, `cache.read`, `cache.write`). A record
is one message: key `opencode:<message id>`, session `session_id`, output = output + reasoning. User messages and
assistant messages without tokens (failed calls) count nothing. opencode is tracked alongside Claude and Qwen, with
its own tile, bar colour (`#6CC4E8`) and rows in the session table; it doesn't count toward "Saved by Qwen".

The database is live and in WAL mode, with recent messages still in `opencode.db-wal`, and SQLite can't share a WAL
database across `\\wsl.localhost`. So when the `.db` or `-wal` file changed (size or modification time), both are
copied to `%TEMP%\rig-meter` and the copy is read: only messages with `time_updated` past the last one read, a
position kept in `source_offsets` like a log's byte offset. A message still being written is read again when it
changes, and the store keeps its largest counts.

#### opencode runs log

`opencode_runs` in the config. When Claude delegates to opencode, the opencode-mcp
helper runs it in a sandbox whose home folder is thrown away, so those messages never reach `opencode.db`. The helper
logs one line per finished run instead, in the Qwen log's format. Both sources add up to the opencode numbers, and no
run is in both. A run counts as one request and one session, whatever its number of steps, with `opencode_run` in the
model column because the log doesn't name the model. Runs without tokens count nothing.

#### Reading the logs

- **Incremental:** the logs only grow. Each file's byte offset is stored in the database (`source_offsets`), so a
  restart doesn't re-read months of transcripts. A file that got shorter was replaced: read it again from the start.
- **Partial lines:** a line without a trailing newline is still being written. Leave it for the next poll.
- **Polling, not file watching:** change notifications don't cross the `\\wsl.localhost` boundary reliably. Poll every
  5 seconds and compare file sizes first, which costs almost nothing.
- **Dedupe Claude requests** by `requestId`, keeping the largest of each count (the final line of a request).
- **Bad lines are skipped and counted,** never fatal. The Agents page shows "3 log lines skipped" when it happens.
- **WSL stays asleep:** touching a `\\wsl.localhost` path boots WSL, so the logs are only read while WSL already runs
  (its memory counter is above zero).
- **Records and offsets are saved in one transaction,** so a crash can neither count a line twice nor skip one.

## Interface

Built with [Slint](https://slint.dev): declarative `.slint` markup compiled into the binary, a single
small `.exe` with no webview, and styling that is fully ours (no OS look to fight). Slint has no chart widget, so
charts are drawn with its `Path` element from SVG path strings that Rust builds; that keeps them cheap and
pixel-exact. Slint's royalty-free license covers desktop apps (see [License](#license)).

**Renderer: software, not GPU.** Measured in phase 0 with a 600-point chart redrawn every second:

| Renderer | CPU (one core) | Working set | Private memory |
|---|---|---|---|
| `renderer-software` | 0.21 % | 34 MB | 5 MB |
| `renderer-femtovg` (OpenGL) | 0.49 % | 139 MB | 112 MB |

Slint only redraws what changed, so the CPU renderer costs less than keeping an OpenGL context alive. With phase 2's
live pages (every collector running, charts redrawn each second) the app uses about 1 % of one core and 40 MB,
or 0.6 % while minimised: pages aren't drawn then, but collecting, storing and alerts go on. NVIDIA's library is half of
the memory. `PLAN.md`, phase 6, lists what each number is made of and which cuts were tried.

**Title bar:** dark theme at window creation, then caption, text and border colours painted from the `Theme` once
the window exists and again whenever the look changes, because Windows' "accent colour on title bars" setting
otherwise paints it blue.

**What a second costs** (`examples/bench.rs`, release build, 1280 × 800, the app's own update plus the repaint of
what changed): 0.1 to 0.5 ms on the Thermals, Processes and Agents pages, 2.5 to 6 ms on the pages with
full-width live charts. It's about the same in all three looks; the scanlines add well under a millisecond. Chart
paths are built and parsed again every second, so they hold whole numbers only (a 1000-high viewbox), written
without `format!`.

Why not the others: **egui** (the previous plan) is fast but looks like a tool, not a product; **Tauri** gives the
most styling freedom but brings a webview and a JS front end; **iced** is close to Slint but has fewer ready widgets
and a less stable API.

### Layout

One window, default 1280 × 800, resizable, dark only. A narrow icon sidebar on the left switches pages; a top bar
shows the time range (Live · 24 h · 7 d · 30 d), active alerts and the last update.

**The time range** applies to the charts of Overview, CPU & GPU, Memory & Storage, Network and Power, and shows only
there (Thermals keeps its live min / max, Processes its 24-hour chart, Agents its own ranges). Live is the last 10
minutes from memory, a point a second. The others are the stored minutes averaged into the same 600 slots, so a slot is
2.4 minutes at 24 h and 72 minutes at 30 d; a slot with no data (the PC was off) is a gap in the line, not a 0.
They reload once a new slot has passed. Values printed as text (tiles, facts) and alerts are always live.

| Page | Contents |
|---|---|
| **Overview** | One tile per area (CPU, GPU, memory, storage, network, power) with the current value, a 10-minute sparkline and a status dot. Alert banner. Today's energy, cost and data used. |
| **CPU & GPU** | Per-core load bars, clocks, temperatures, power, throttling markers on the chart. The load charts are shaded where Claude worked and where the local model ran. |
| **Memory & Storage** | Memory breakdown including WSL, drives with free space bars, disk throughput chart. |
| **Network** | Live up/down chart, latency/jitter/loss chart, speed test history with a "Run now" button, data used per day. |
| **Power** | System W, measured or estimated, with the CPU and GPU parts, kWh and cost per day and month. |
| **Thermals** | Every sensor and fan, grouped by hardware, with min / max over the last 10 minutes. |
| **Processes** | Top 10 by CPU and by memory now, grouped by name (every `chrome` together, with their count); click the 24-hour CPU chart to see the snapshot from that moment. |
| **Agents** | The token meter: stat tiles (Claude output, Claude input with cache-read %, Qwen output with ok %, tokens saved "upper bound", opencode output; Claude's cost at API prices, also for the last 5 hours and 7 days; GPU energy of the local runs with tokens per Wh), tokens-per-day stacked bars, and a sortable table by session, model or project with context size, tool calls, failed % and cost. |
| **Timeline** | The last 7 days next to the 7 before: energy, hottest CPU and GPU minute, median download, packet loss, agent output. Below, what happened, newest first: alerts raised and over, hardware errors, unexpected shutdowns, sleep and wake, app crashes. |
| **Settings** | Launch on startup and Windows notifications, on or off. |

### Style

- Colours live in one Slint `global Theme`, so changing the look means editing one file.
- Two looks, switched at the bottom of the sidebar and kept in the config's `[ui]` section:
  - **Default**: the colours below, rounded corners, the system font.
  - **Terminal**: amber on near-black, square corners, Consolas (on every Windows, no font file to ship), upper-case
    titles, the selected page highlighted like a cursor line. Optional **scanlines** put a faint dark line over every
    third row of pixels.
- Background `#0D1117`, surfaces `#161B22` / `#1F2630`, borders `#2A3340`, text `#E6EDF3`, muted text `#8B98A5`.
- One accent per area, the same on every page: CPU `#4F8CFF`, GPU `#A970FF`, memory `#2BC4A8`, storage `#5FB3C8`,
  network `#3FCF8E`, power `#F5A524`. Warning `#F5A524`, critical `#F7555B`.
- Agents page: Claude `#E07A5F`, Qwen `#E46FB4`, opencode `#6CC4E8`.
- Cards side by side share their row evenly, and text that changes every second is elided rather than allowed to
  widen its card, so a reading gaining a digit never moves the layout.
- Numbers in a tabular (monospaced digits) font so they don't jitter while updating; short forms in tiles
  (`12.4k`, `1.2M`, `3.4 GB`).
- Status dots: green / amber / red against the thresholds in the config.

### Alerts

Thresholds in `config.toml`, checked once a second against the latest readings (`alerts.rs`):

| Alert | When | Level |
|---|---|---|
| CPU or GPU temperature | at or over `temp_c` (90 °C) | critical |
| CPU throttling | the throttling flag is set | warning |
| GPU throttling from heat | NVML says heat holds the clock back | warning |
| A drive too hot | at or over the drive's own warning temperature | critical |
| A drive wearing out | spare blocks at or under the drive's own threshold | critical |
| A drive filling up | under `disk_free_pct` (10 %) free | critical |
| Packet loss, per ping target | at or over `packet_loss_pct` (2 %) of the last 60 pings | critical |
| Slow internet | the last speed test under half of `plan_down_mbps` or `plan_up_mbps` (only when set) | warning |

A breach must last `hold_seconds` (30) before its alert shows, and an alert must be clear as long before it goes, so
neither a spike nor a value hovering at its limit flickers the banner. While shown, its message follows the value
("CPU at 92 °C"). Raising and clearing are stored in the `events` table. Active alerts, worst first, fill a banner on
the Overview; other pages show the worst in the top bar, with "+N more".

A raised alert also shows as a Windows notification (`notify.rs`), unless `notifications` is off. It uses a
notification area icon, whose messages Windows 10 and 11 show as toasts: no extra crate or app registration. The icon
stays while an alert is active.

## Storage

**SQLite** in WAL mode, through **Diesel**. SQLite is one file, needs no server, and handles this write rate easily
when inserts are batched. Diesel is the Rust equivalent of a Prisma or Sequelize schema:

- `core/migrations/<date>_<name>/up.sql` and `down.sql` define the schema; `diesel migration generate` creates them.
- `diesel print-schema` writes `core/src/db/schema.rs`, the typed table definitions, from the migrated database.
- `core/src/db/models.rs` holds `Queryable` / `Insertable` structs; a typo in a column or a type mismatch is a compile
  error.
- Migrations are embedded in the binary (`diesel_migrations::embed_migrations!`) and run at startup, so updating the
  app updates the database.
- Diesel is synchronous, which fits the threading model below; no async runtime is needed.

`libsqlite3-sys` with the `bundled` feature compiles SQLite into the `.exe`, so nothing needs installing on Windows.

### Schema

```
metrics        id, key ("cpu.package.temp")                labels and units live in code
samples        metric_id, ts, value                       1-minute averages      PK (metric_id, ts), WITHOUT ROWID
speed_tests    id, ts, down_mbps, up_mbps, idle_ms, loaded_ms, server, error
process_snaps  ts, name, count, cpu_pct, mem_mb           top processes per minute PK (ts, name), WITHOUT ROWID
events         id, ts, kind (alert, alert_cleared, shutdown, app_crash, …), subject, message      index on ts
usage_records  one row per Claude request or Qwen call     columns as UsageRecord below; UNIQUE dedupe_key, index on ts
tool_calls     id, record_id, failed                      tools Claude called                    WITHOUT ROWID
run_energy     record_id, gpu_wh                          GPU energy of one local run
source_offsets path, byte_offset                          incremental log reading                WITHOUT ROWID
```

Each table arrives in a migration with the phase that first uses it.

`ts` is Unix seconds (`BIGINT`): small, fast to index and compare. Metrics are rows, not columns, so a new sensor
needs no migration: it gets a new `metrics` row the first time it's seen.

### Retention and size

| Table | Kept | Size |
|---|---|---|
| `samples` | 32 days | 21 bytes a row; 18 metrics × 46,080 minutes ≈ 17 MB |
| `process_snaps` | 25 hours | at most 20 rows a minute |
| everything else | forever | small |

Only what a page reads back is stored (`STORED` in `db/samples.rs`): the other metrics are live only. 32 days is what
the longest chart needs, and a day more. Once an hour the writer deletes expired rows. Live charts read memory.

### Pragmas

`journal_mode=WAL`, `synchronous=NORMAL`, `auto_vacuum=INCREMENTAL` (with `incremental_vacuum` after each cleanup),
`busy_timeout=5000`. Samples go in once a minute, in one transaction: about 3 KB/s written in all.

Measured with 32 days of rows: one metric's 30-day chart reads in 15 ms.

### Changing the schema

```bash
cd core
diesel migration generate <name>                        # then write up.sql and down.sql
diesel migration run --database-url /tmp/schema.db      # also regenerates src/db/schema.rs
diesel migration redo --database-url /tmp/schema.db     # checks down.sql
```

The app applies new migrations itself on start.

## Architecture

Two crates: `rig-meter`, the app, and `rig-core` in `core/`, everything that doesn't need Slint. The tests are in
`rig-core`, so they build without it.

```
ui/
  app.slint            window, sidebar, page switching; every property Rust sets
  theme.slint          global Theme: colours, spacing, fonts, status colours
  widgets.slint        Card, TileView, LineChart, BarRow, ColumnBar, FactList, Legend, Pill, StatCard, StackedBars,
                       UsageTable
  pages.slint          one component per page
  icon.png, icon.ico   the window icon and the .exe icon (icon.rc, embedded by build.rs)
src/                   the app
  main.rs              start threads, open the database, show the window
  lib.rs               the modules, so the examples can use them
  ui_bridge.rs         fills the visible page once a second (with the *_page.rs files, the only Slint-aware code)
  agents_page.rs       the Agents page: reads usage from the database every 5 s while it's open
  network_page.rs      the Network page: throughput, ping, speed tests, data used per day
  processes_page.rs    the Processes page: top lists now or at a picked moment, 24-hour CPU chart
  timeline_page.rs     the Timeline page: the events table
  settings_page.rs     the Settings page
  power_page.rs        the Power page: live estimate, energy per day and month (read once a minute)
core/
  src/
    alerts.rs          thresholds, the hold before an alert shows or clears
    registry.rs        reading the user's registry
    notify.rs          Windows notifications
    startup.rs         launch at login, through the registry
    single_instance.rs one copy at a time: a second launch shows the open window and quits
    thermals.rs        the Thermals page's rows: grouped sensors with min / max
    usage.rs           token sums, ranges, per-day bars, table sorting
    live.rs            in-memory ring buffers (last 10 min at 1 s) for live charts
    history.rs         the top bar's range and the chart values for it: live, or stored minutes in 600 slots
    chart.rs           SVG path strings for charts, broken at gaps
    format.rs          numbers as the UI shows them
    status.rs          ok / warning / critical levels
    sample.rs          Sample { key, ts, value }
    wide.rs            UTF-16 strings for Windows calls
    config.rs          config.toml
    energy.rs          energy per day and month, read once a minute
    gpu_energy.rs      the GPU energy of a local model run, from the last hour's power
    network_history.rs speed tests and data used per day, read for the Network page
    collectors/
      mod.rs           the collector thread and its schedule
      system.rs        CPU, memory, drives, network throughput, uptime
      adapters.rs      network adapters and their byte counters
      pdh.rs           Windows performance counter queries
      disk_io.rs       disk throughput and active time (PDH)
      process_list.rs  every running process, from one Windows call
      processes.rs     process count, WSL memory, CPU and memory per process name
      agents/          the agents thread: locate.rs (finds the files), log_file.rs (incremental reads), claude.rs,
                       qwen.rs, opencode.rs
      gpu.rs           NVML (NVIDIA)
      lhm.rs           LibreHardwareMonitor: CPU sensors, thermals, GPU fallback
      plug.rs          the smart plug; http.rs has the requests it shares with lhm.rs
      power.rs         system power, energy and cost maths
      background.rs    the background thread: what's too slow for the one-second beat
      event_log.rs     the Windows event log
      wifi.rs          the Wi-Fi connection
      wsl_disk.rs      the size of each WSL distro's virtual disk
      ping.rs          the ping thread: ICMP to the gateway and internet hosts
      speedtest.rs     the speed test thread (Cloudflare)
    db/
      mod.rs           open, pragmas, embedded migrations
      schema.rs        generated by `diesel print-schema`
      models.rs        Queryable / Insertable structs
      samples.rs       which metrics are stored; write and read them
      usage.rs         store usage records and offsets; the Agents page queries
      events.rs        alerts and Windows events
      network.rs       speed test history; traffic sums per day
      processes.rs     process snapshots
      maintenance.rs   retention
      weekly.rs        one week in a few numbers, for the Timeline
      writer.rs        the writer thread and the 1-minute averager
  migrations/          Diesel migrations
  tests/
    all/               the tests, one program: a file per area, listed in main.rs
    fixtures/          sample input
vendor/
  icu_segmenter_data/  a dependency of Slint without its 3 MB of dictionaries: see its src/lib.rs
.github/workflows/
  release.yml          builds and publishes the .exe when a version tag is pushed
tools/
  build.sh             the release .exe, with target/ kept small
  install.sh           build, back up the data, update the desktop .exe
  make_icon.py         draws ui/icon.png and ui/icon.ico
```

### Threads

No async runtime: `std::thread` and `std::sync::mpsc` are enough.

- **Collector thread:** wakes every second and runs each collector whose interval is due. Sends samples to the live
  buffers and the writer.
- **Ping thread:** every 5 seconds, separate because a lost ping blocks for its 1-second timeout.
- **Speed test thread:** separate, because a test takes 10–20 seconds and would block the other collectors. Waits on
  a channel for "Run now" or the next scheduled time.
- **Background thread:** the sources too slow for the collector: Wi-Fi every 5 seconds, the Windows event log and
  WSL disk sizes once a minute.
- **Agents thread:** polls the log files every 5 seconds.
- **Writer thread:** owns the only write connection; writes once a minute, deletes expired rows once an hour.
- **UI thread:** a `slint::Timer` every second drains the latest snapshot and updates the models. History queries
  use their own read-only connection (WAL allows reads during writes).

Every collector is independent: one that fails (LHM not running, no NVIDIA GPU) marks its metrics "unavailable" and
the rest continue.

### Agent token record

```rust
pub struct UsageRecord {
    pub dedupe_key: String,         // Claude requestId (or message id), or the Qwen key above; UNIQUE
    pub ts: i64,                    // Unix seconds, UTC
    pub agent: String,              // "claude", "subagent" or "qwen"
    pub project: String,            // folder name, e.g. "my-app"
    pub session: Option<String>,    // Claude session id
    pub model: String,              // "qwen" for Qwen
    pub tool: Option<String>,       // Qwen only
    pub input: i64,                 // uncached input
    pub cache_write: i64,
    pub cache_read: i64,
    pub output: i64,
    pub ok: Option<bool>,           // Qwen only
    pub returned_chars: i64,        // Qwen only
    pub thinking: i64,              // part of output
    pub seconds: i64,               // local runs: how long it took; 0 when unknown
    pub tool_calls: Vec<String>,    // Claude only: ids, stored in tool_calls
}
```

### Crates

| Crate | Why |
|---|---|
| `slint` (+ `slint-build`) | UI; only `backend-winit` and `renderer-software` features |
| `nvml-wrapper` | NVIDIA GPU, including power |
| `windows-sys` | CPU, memory, drives, network, processes, PDH counters, the event log, Wi-Fi, notifications, `IcmpSendEcho`, `GetBestRoute`: raw bindings, lighter than `windows` |
| `ureq` (`native-tls-no-default`) | blocking HTTP: LHM JSON and the speed test, TLS through Windows' schannel |
| `diesel` (`sqlite`), `diesel_migrations`, `libsqlite3-sys` (`bundled`) | typed database access and migrations |
| `serde`, `serde_json` | log lines and LHM JSON, with `#[serde(default)]`, ignoring unknown fields |
| `chrono` | timestamps; Qwen's local `ts` gets the machine's offset |
| `toml`, `dirs` | `config.toml` |

### Configuration

`%APPDATA%\rig-meter\config.toml`, written with defaults on first run. The database is `rig-meter.db` in the same
folder.

```toml
[agents]
claude_projects = ''         # empty = looked for; or e.g. '\\wsl.localhost\Ubuntu\home\user\.claude\projects'
opencode_db = ''             # the same
qwen_usage = ''              # a helper's log; empty = none
opencode_runs = ''           # the same

[sensors]
lhm_url = 'http://localhost:8085/data.json'

[network]
ping_targets = ['gateway', '1.1.1.1']
speedtest_minutes = 120    # 0 = only on demand
plan_down_mbps = 0         # 0 = no speed alert
plan_up_mbps = 0

[power]
plug_url = ''              # a Shelly or Tasmota plug's status; empty = estimate
baseline_watts = 40
price_per_kwh = 0.0
currency = 'USD'          # only a label next to costs

[alerts]
temp_c = 90
disk_free_pct = 10
packet_loss_pct = 2
hold_seconds = 30
notifications = true       # switched on the Settings page

[prices.claude-opus-5-5]   # USD per million tokens; one table per model, and the list replaces the built-in one
input = 4.0
cache_write = 8.0
cache_read = 0.2
output = 20.0

[ui]
terminal = false           # switched in the sidebar, saved here
scanlines = false
```

A missing source isn't an error: its tiles show "not found" or "not running" with the reason, and the rest works.

## Building

The app is a Windows binary, built from WSL. `.cargo/config.toml` sets the target to `x86_64-pc-windows-gnu`, and
`cargo test` runs the test `.exe` on Windows through WSL interop.

```bash
sudo apt install mingw-w64                       # once: the Windows linker
rustup target add x86_64-pc-windows-gnu          # once
cargo install diesel_cli --no-default-features --features sqlite-bundled   # once, for schema changes
tools/build.sh   # target/x86_64-pc-windows-gnu/release/rig-meter.exe, a single file
```

`tools/build.sh` is `cargo build --release` plus two things cargo doesn't do: it keeps your home folder's name out of
the `.exe` (panic messages hold source paths), and it clears `target/` first when that has grown past 4 GB.

`#![windows_subsystem = "windows"]` in `main.rs` so no console window opens.

To install or update your own build, run `tools/install.sh`. It builds the release `.exe`, closes the app if it's open (as if with the
X, so the last readings are saved), copies the database and settings to `%APPDATA%\rig-meter\backup`, replaces
`rig-meter.exe` on the desktop and opens it. The history isn't in the `.exe`, so updating never loses it. Only the
backup from before the latest update is kept. To restore it, close the app, delete `rig-meter.db*` and copy the
backup's files back.

**Launch on startup** (Settings page, `startup.rs`) adds the running `.exe` to
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, which needs no admin rights. The registry is the only place it's
kept: the page reads it there, so it also shows "Off" when the entry was switched off in Task Manager or the `.exe`
has moved since (switch it on again from the new place).

**Releases** are built by GitHub (`.github/workflows/release.yml`) when a tag like `v0.1.0` is pushed. Set `version` in
`Cargo.toml` first, and write the release notes as the tag's message: `git tag -a v0.1.0`.

The icon (a live chart on a dark card, in the default look's colours) is drawn by `tools/make_icon.py` with the Python
standard library; run it again after changing the design. `build.rs` embeds `ui/icon.ico` in the `.exe` with
`embed-resource` (mingw's `windres`), and the window uses `ui/icon.png`.

## Testing

```bash
cargo test -p rig-core                # all the tests, without building Slint: about 0.6 GB in target/
cargo test -p rig-core alerts_test    # one area
```

Plain `cargo test` runs the same tests but also builds the app and the examples: about 2.1 GB. A release build takes
about 1.5 GB. Cargo never deletes old builds, so changing crates, settings or Rust versions
adds up to many GB: `tools/build.sh` clears them past 4 GB, and `cargo clean` does at any time.

The tests are one program, `core/tests/all`, because each file directly in `core/tests/` would link its own copy of
the crate.

- `agents/locate.rs`: which home wins, paths already set, files that appear later.
- `collectors/agents/*`: parse sample lines: usage lines, non-assistant lines, unknown fields, a broken line, missing
  optional fields, subagent and `<synthetic>` lines, timestamps with an offset, Qwen local times.
- Agent log reading: incremental reads with a temp file. Append lines, append a partial line then finish it,
  truncate and rewrite.
- `collectors/lhm.rs`: flatten a saved `data.json` (fixture) into the expected metric keys; missing sensors, the
  Tctl fallback and throttling, GPU left to NVML, an integrated GPU's power left out, limit sensors skipped.
- `collectors/ping.rs`, `speedtest.rs`: the maths (jitter, loss window, samples, schedule, `server-timing`, `cf-ray`,
  median); a real ping to loopback. The live speed test is `#[ignore]`d (it moves 35 MB):
  `cargo test -p rig-core -- --ignored`.
- `network_history.rs`, `db/network.rs`: bytes per day with virtual adapters left out, from an in-memory database;
  speed tests stored, newest first, the last one's time.
- `collectors/power.rs`, `energy.rs`: the estimate, energy across gaps (a sleeping PC must not count the gap),
  local days, cost; energy for today, the month and 30 days from an in-memory database.
- `collectors/processes.rs`, `db/processes.rs`: processes grouped by name and CPU time made a
  share of all cores, new and reused ids; the top lists; the snapshot at or before a moment, and its retention.
- `thermals.rs`: grouping, min / max over the live window, two balanced columns.
- `collectors/system.rs`: network byte counter resets (a counter that went down means a reboot or adapter reset).
- `db/`: migrations run on an empty in-memory DB; minute averages; retention deletes only
  expired rows; usage dedupe keeps the largest counts, offsets persist, totals per range and project, per-day and
  session grouping.
- `usage.rs`: ranges, tokens saved, ok %, per-day bar fractions, table sorting, cost per model.
- Thinking, tool calls and their failures, context size and the table's groupings (`agents_detail_test.rs`).
- Run energy (queued runs, missing samples, other metrics) and activity on the charts (`runs_test.rs`).
- `alerts.rs`, `db/events.rs`: each threshold at its limit, the hold before showing and clearing, spikes and hovering
  values that must not flicker, a hold of 0, the events stored, newest first.
- `collectors/event_log.rs`: each kind of event from its XML, others ignored, nothing read twice from the real log.
- Drive health from the LHM fixture, each drive and GPU alert at its limit (`hardware_test.rs`).
- `startup.rs`: on, off, another copy's entry, switched off in Task Manager, all under a throwaway registry key.
- `single_instance.rs`: a second copy refused, the next one allowed once the first has quit, under throwaway names.
- `format.rs`, `status.rs`, `chart.rs`, `live.rs`: number formats and rounding edges, levels at their thresholds,
  chart paths (gaps break lines and areas, a lone point is a dash), the 10-minute window and stale values.
- `history.rs`: pill order, a day of minutes into slots with the gaps left empty, Live reading memory.
- Smart plug replies (Shelly, Tasmota, broken) and the weekly numbers (`plug_and_week_test.rs`).
- Collectors: smoke tests against the real Windows APIs (they run on Windows through WSL interop).
- The UI itself isn't unit-tested; keep logic out of `ui_bridge.rs` and the `.slint` files so it doesn't need to be.
- To look at a page without a screen, `examples/snapshot.rs` renders it offscreen (Slint's software renderer) with
  made-up readings and writes three frames, a second apart, as BMP files:
  `cargo run --example snapshot -- <page number> <width> <height> <Windows output folder> [start second] [look]`,
  where the look is `default`, `terminal` or `scanlines`. Comparing frames shows layouts that move as values change.
- `examples/bench.rs` times each page the same way: opening it, then a minute of one-second ticks:
  `cargo run --release --example bench -- [look] [width] [height] [ticks]`. Both examples share the offscreen
  window and the made-up readings in `examples/common/`.

## Out of scope (for now)

- Tier 2 metrics (listed above).
- Remote access, multiple PCs, or a web dashboard.
- Controlling anything (fan curves, power plans, killing processes): rig-meter only watches.

## License

[MIT](LICENSE). `vendor/icu_segmenter_data` keeps its own, the [Unicode License](vendor/icu_segmenter_data/LICENSE).
Slint is used under its royalty-free license, which asks for this badge to stay on the project's page:

[<img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-whitebg.png" alt="Made with Slint" width="140">](https://slint.dev)
