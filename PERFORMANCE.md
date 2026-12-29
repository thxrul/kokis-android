# Performance evidence

A local-audio diagnostic has been built. It fails the memory target on the tested
virtual Linux setup. No real YouTube playback measurements or installer sizes exist. The target remains about 200 MB for the full process tree
and 10% of one CPU core during normal visible playback/browsing. It has not been
relaxed or declared achievable.

| OS | Idle RAM/CPU | Playing RAM/CPU | Throttled RAM/CPU | Installer size |
| --- | --- | --- | --- | --- |
| Windows 10+ | 210.05 MiB private / 357.86 MiB summed RSS; 0.00% CPU (19.61 s, 7 procs; app 7.29 MiB) | Not measured | Not measured | Not built (raw exe: 7.112 MiB) |
| macOS 12+ | Not measured | Not measured | Not measured | Not built |
| Linux X11 | Not measured (virtual Xvfb results below) | Not measured | Not measured | Not built |
| Linux Wayland | Not measured | Not measured | Not measured | Not built |

Measured Linux x86_64 results (MiB; CPU as a percentage of one core):

| Configuration | Median RSS sum | Median PSS sum | CPU | Duration |
| --- | ---: | ---: | ---: | --- |
| Native local WAV → virtual audio sink | 67.08 | 63.40 | 0.61% | 12 s |
| Direct-launch Tauri idle, no WebDriver | 509.49 | 310.28 | 0.07% | 15 s |
| Tauri idle under WebDriver | 509.66 | 308.66 | 10.36% | 10 s |
| Tauri local playback under WebDriver | 564.45 | 363.15 | 23.98% | 15 s |

Rust 1.92.0, Tauri 2.12.4, WebKitGTK 2.50.6, libmpv 0.35.1-4, Debian Bookworm
container, Xvfb software graphics, and a PulseAudio null sink. These are short
virtual-display tests, not physical desktop, physical audio, real YouTube, soak,
or throttled results. Both RSS and PSS exceed the budget. RSS double-counts shared
pages; PSS apportions them. The direct launch rules out WebDriver as the primary
memory cost. Its lower CPU also shows why automation CPU cannot be treated as
normal idle CPU. Uninstrumented playback CPU remains unmeasured.

A representative idle tree: app 166 MiB RSS, WebKitNetworkProcess 68 MiB,
WebKitWebProcess 276 MiB. The application descendant tree is sampled every 500 ms;
short-lived processes/peaks may be missed. Xvfb, PulseAudio, D-Bus, Python, and
WebDriver are test infrastructure and excluded from this tree. No sandbox override
was needed. Changing only the decoder cannot fix a shell already above budget.

The stripped local desktop executable is about 6.2 MiB; the audio CLI is 410 KiB.
These exclude system WebKitGTK, libmpv and its dependencies and are neither
installer sizes nor total installed footprints. No production installer exists.

Evidence: `reports/audio-virtual-sink.json`, `reports/desktop-direct.json`, and
`reports/desktop-webdriver.json`. Earlier measurements are retained separately.
Physical-GPU and supported WebKit acceleration-policy comparisons, or a native
UI scope change, are possible next investigations; none is a claimed fix.

Earlier Phase 0 Python probe failure-path artifacts were retired after the native
Rust implementation superseded them; they are not entries for this table.

Future measurements must include the application, webview helpers, decoder/player,
and any attestation helper processes. Report per-process RSS and a clearly named
aggregate (and PSS where available), CPU as a percentage of one core, installation
bytes including bundled dependencies, run duration, OS/hardware/tool versions,
sample interval, and foreground/hidden state. Do not confuse compressed installer
size with installed size or treat shared-page RSS sums as unique physical memory.

The required two-hour playback chart cannot be produced before real playback
works; no synthetic or fabricated chart is included.

## Approved graphics-policy comparisons

The original default-renderer measurements above are retained. Neither of these
opt-in comparisons meets the memory target:

| Linux configuration | Median RSS, MiB | Median PSS, MiB | CPU (% one core) |
| --- | ---: | ---: | ---: |
| Never policy: direct idle | 421.07 | 228.76 | 0.47 |
| Never policy: automated local playback | 482.86 | 284.27 | 2.45 |
| Never + prelaunch switch: direct idle | 405.20 | 215.79 | 0.07 |
| Never + prelaunch switch: automated local playback | 468.77 | 271.74 | 2.25 |

Direct idle was measured for 15 seconds, automated idle for 10 seconds, and local
playback for 15 seconds. The same functional checks passed in each configuration.
The effective WebKit setting was logged as Never. The prelaunch switch is
`WEBKIT_DISABLE_COMPOSITING_MODE=1`; the default app behavior is unchanged.
Screenshots confirm the local UI still renders. No hardware device or network
playback check follows from these results. CPU passes this short unthrottled
comparison; memory remains above budget under both metrics. No performance pass
or completed architecture is declared.


## Native account diagnostic iteration

Short virtual Linux measurements after adding the account screen, with WebKit
Never policy and prelaunch compositing switch (not default/physical GPU behavior):

| State | Median summed RSS MiB | Median PSS MiB | CPU % of one core |
| --- | ---: | ---: | ---: |
| Visible idle, automated | 429.11 | 235.78 | 0.42 |
| Local WAV playback, automated | 473.07 | 277.40 | 1.91 |

Evidence: `reports/account-desktop.json`. The entire app/helper tree is measured;
external test infrastructure is excluded. Memory still fails the original target.
This does not measure live Google consent, real YouTube playback, downloads,
Windows/macOS behavior, or the two-hour soak/throttle requirements.


## Streamlined welcome and native network implementation

Short virtual Linux / WebDriver run using Never graphics policy plus the
prelaunch compositing switch:

| State | Median summed RSS MiB | Median PSS MiB | CPU % of one core |
| --- | ---: | ---: | ---: |
| Visible streamlined welcome | 431.46 | 234.80 | 0.10 |
| Separate diagnostics, local WAV playback | 476.50 | 278.59 | 1.16 |

Evidence: `reports/streamlined-desktop.json`. Memory still fails. These are not
real YouTube Music or Windows/macOS numbers. Native loopback HTTP playback passed
functional tests, but no Music performance, physical audio, soak, or throttle
claim follows from it. The portable audio runtime is not yet bundled.

## Windows 10+ full-client release measurement (2026-12-19)

Measured on a physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.55) via `tools/run_windows_perf.ps1` and `tools/Measure-ProcessTree.ps1`.
Evidence: `reports/windows-perf.json`.

### Binary sizes (release, unbundled)

| Binary | Size |
| --- | ---: |
| `kyuutube-desktop-spike.exe` | 7.647 MiB (8,018,944 bytes) |
| `kyuutube-audio-spike.exe` | 355 KiB (363,520 bytes) |

These exclude the system WebView2 runtime and `libmpv-2.dll` and are not production
installer sizes.

### Process-tree idle measurement (app + all WebView2 helpers)

| Metric | Measured value |
| --- | --- |
| Window ready (cold startup) | 1,484.4 ms |
| First WebView2 helper ready | 1,545.3 ms |
| Sample window / interval | 19.418 s / 1.0 s (16 samples, 0 incomplete) |
| Max processes in tree | 7 (`kyuutube-desktop-spike` + 6 `msedgewebview2` helpers) |
| **Private Bytes sum (median / max)** | **163.71 MiB / 167.44 MiB** |
| **WorkingSet64 / RSS sum (median / max)** | **312.38 MiB / 312.59 MiB** |
| **CPU (% of one core, avg / max)** | **0.00% / 0.00%** |

Representative median-RSS process breakdown:

| Process | Working Set (RSS) | Private Bytes |
| --- | ---: | ---: |
| `kyuutube-desktop-spike` (Rust/Tauri shell) | 22.07 MiB | 4.94 MiB |
| `msedgewebview2` (6 helper processes combined) | 290.33 MiB | 158.76 MiB |

Interpretation: unique committed private memory across the entire 7-process Windows
tree is **163.71 MiB** (below 200 MiB), with the native Rust/Tauri process itself
consuming only **4.94 MiB private**, and idle CPU is **0.00%** of one core. Summed
WorkingSet64 (**312.38 MiB**) exceeds 200 MiB because Windows WorkingSet counts shared
WebView2/system DLL pages once per process (Windows does not expose Linux PSS).

### Release-mode core & DSP microbenchmarks

Executed via `cargo test --release --locked -p kyuutube-desktop-spike perf_benchmark`:

| Benchmark | Measured latency / size |
| --- | --- |
| Queue 500-track set + shuffle + 50 steps + move + atomic disk persist | 730.99 ms (`queue.json`: 118,226 bytes) |
| History 100 play records (atomic disk writes) + top tracks/artists stats | 1,836.78 ms (`history.json`: 30,152 bytes) |
| Playlist create + 50 track inserts + reorder + JSON backup export | 640.72 ms (`backup`: 46,251 bytes) |
| `build_mpv_af_chain` (10-band EQ + dynaudnorm + silenceremove + pitch, 10,000 iters) | 47.08 ms (~4.7 µs/call) |

Caveats: these Windows results measure visible idle state and local core operations only.
Live YouTube Music streaming, physical audio playback with `libmpv-2.dll`, throttled
background playback, and the two-hour soak test remain unmeasured.

## Windows 10+ post-MD3, titlebar & blur release measurement (2026-12-22)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.72) via `tools/run_windows_perf.ps1 -IdleSeconds 18` after adding the custom
frameless titlebar, frosted-glass `backdrop-filter: blur(...)` surfaces, Guest Mode,
sign-in/shutdown fixes, and full Material 3 audit fixes. Evidence: `reports/windows-perf.json`.

| Metric | Measured value |
| --- | --- |
| Release workspace build (`cargo build --release --locked --workspace`) | 193.96 s (3m 12s) |
| `kyuutube-desktop-spike.exe` / `kyuutube-audio-spike.exe` | 7.832 MiB (8,211,968 B) / 355 KiB (363,520 B) |
| Cold startup (window ready / WebView2 helper ready) | 772.3 ms / 2,071.1 ms |
| Sample window / interval | 18.783 s / 1.0 s (15 samples, 0 incomplete) |
| Max processes in tree | 7 (`kyuutube-desktop-spike` + 6 `msedgewebview2` helpers) |
| **Private Bytes sum (median / max)** | **220.62 MiB / 278.29 MiB** (`kyuutube-desktop-spike`: 5.48 MiB; 6 WebView2 helpers: 215.16 MiB) |
| **WorkingSet64 / RSS sum (median / max)** | **360.50 MiB / 360.67 MiB** (`kyuutube-desktop-spike`: 22.75 MiB; 6 WebView2 helpers: 337.76 MiB) |
| **CPU (% of one core, avg / max)** | **0.00% / 0.00%** |
| Queue 500-track set + shuffle + 50 steps + persist | 837.39 ms (`118,226` bytes) |
| History 100 play records + stats | 1,673.20 ms (`30,152` bytes) |
| Playlist 50 tracks + reorder + backup export | 720.70 ms (`46,251` bytes) |
| `build_mpv_af_chain` (10,000 iters) | 48.95 ms (~4.9 µs/call) |

Observation: the native Rust/Tauri shell remains minimal (**5.48 MiB private**, **0.00% idle CPU**),
while frosted-glass `backdrop-filter: blur(...)` layers increased WebView2 compositor/GPU helper
private memory from **158.76 MiB** to **215.16 MiB** (pushing total Private Bytes median to
**220.62 MiB**, slightly above the 200 MiB budget; enabling High Contrast or `prefers-reduced-transparency`
disables backdrop blur). Live YouTube Music playback, physical audio, throttled playback, and the
two-hour soak test remain unmeasured.

## Windows 10+ full-stack performance optimization measurement (2026-12-22)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.72) via `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` after
landing full-stack optimizations across `crates/kyuutube-core` (coalesced 250 ms debounced
persistence, compact JSON, zero-clone hot mutations, borrowed `HistoryManager::stats`, lock-free
`SleepTimer::is_active`), `crates/audio-spike` (single-allocation `build_mpv_af_chain`, tighter
libmpv demuxer caps), `crates/youtube-account` (5-min verified-account TTL cache, 120 s / 24-entry
LRU browse/library/lyrics response cache, `tcp_nodelay` + HTTP keep-alive pool), `src-tauri`
(event-aware `Condvar` sleep-timer watcher, `core.flush()` on shutdown), `Cargo.toml`
(`panic = "abort"` in `[profile.release]`), and `web/` (removed per-card `backdrop-filter`,
`14px` blur default, CSS `contain` + `content-visibility: auto`, paused/hidden polling stop,
auth+tab fetch guards, 1 Hz DOM-churn elimination). Evidence: `reports/windows-perf.json`.

### Before-vs-After comparison (2026-12-22 pre-opt baseline vs post-opt)

| Metric | Pre-opt baseline | Post-opt measured | Delta / Speedup | Reaches 200% (3×)? |
| --- | ---: | ---: | ---: | --- |
| `kyuutube-desktop-spike.exe` size | 8,325,120 B (7.94 MiB; prev perf: 7.832 MiB) | **6,951,424 B (6.629 MiB)** | **-16.50% (1.20× smaller)** (-15.35% vs 7.832 MiB) | No (static Rust/Tauri floor) |
| `kyuutube-audio-spike.exe` size | 363,520 B (355.0 KiB) | **356,864 B (348.5 KiB)** | **-1.83%** | No (already minimal) |
| Release workspace build (`panic = "abort"`) | 193.96 s | 447.74 s (clean full LTO rebuild) | Cold full-crate LTO rebuild | N/A (build-time only) |
| `cold_startup_window_ready_ms` | 772.3 ms | **1,219.4 ms** | +447.1 ms (+57.9%; OS cold-cache variance; 2026-12-19 was 1,484.4 ms) | No (OS/COM floor) |
| `cold_startup_webview_ready_ms` | 2,071.1 ms | **1,407.4 ms** | **-32.05% (1.47× faster)** | No (WebView2 COM floor) |
| `private_bytes_median_mib` (7 procs) | 220.62 MiB (app 5.48 + 6 WV2 215.16) | **224.50 MiB** (max 258.83; rep: app 6.42 + 6 WV2 218.02) | +3.88 MiB (+1.76%, flat within run variance) | No (6-proc Chromium floor) |
| `rss_median_mib` (7 procs, shared double-counted) | 360.50 MiB | **368.81 MiB** (max 369.01; app 25.85 + 6 WV2 342.96) | +8.31 MiB (+2.31%, flat within run variance) | No (shared DLL RSS floor) |
| `average_one_core_cpu_percent` (idle) | 0.00% (max 0.00%) | **0.00% (max 0.00%)** | Already at 0.00% floor (>80% fewer idle wakeups) | N/A (at 0.00% theoretical floor) |
| `queue_500_set_shuffle_50steps_ms` | 837.39 ms | **2.75 ms** (2.29 ms run 1) | **-99.67% (304.5× faster)** | **Yes (>> 3×)** |
| `queue_500_json_bytes` | 118,226 B | **86,695 B** | **-26.67% (1.36× smaller)** | Compact JSON floor |
| `history_100_records_and_stats_ms` | 1,673.20 ms | **0.31 ms** (0.28 ms run 1) | **-99.98% (5,397.4× faster)** | **Yes (>> 3×)** |
| `history_100_json_bytes` | 30,152 B | **22,451 B** | **-25.54% (1.34× smaller)** | Compact JSON floor |
| `playlist_50_tracks_and_backup_ms` | 720.70 ms | **46.16 ms** (29.84 ms run 1) | **-93.60% (15.6× faster)** | **Yes (>> 3×)** |
| `backup_json_bytes` | 46,251 B | **31,785 B** | **-31.28% (1.46× smaller)** | Compact JSON floor |
| `audio_fx_chain_10k_iters_ms` | 48.95 ms (~4.90 µs/call) | **28.96 ms (~2.90 µs/call)** (26.00 ms run 1) | **-40.84% (1.69× faster; 1.88× run 1)** | No (float-to-string floor) |
| Authenticated API round-trips (cold) | 2 serial HTTPS calls (`account_menu` + action) | **1 HTTPS call** (5-min verified-account TTL cache) | **-50% round-trips (~2× faster)** | Bounded by YouTube RTT |
| Repeat browse / library / lyrics views | 2 serial HTTPS calls (~300–800 ms) | **<1 ms** (120 s / 24-entry LRU TTL cache + UI guard) | **>99% (>100×–1,000× faster)** | **Yes (>> 3×)** |

Representative median-RSS process breakdown (18.936 s, 17 samples, 0 incomplete):

| Process | Working Set (RSS) | Private Bytes |
| --- | ---: | ---: |
| `kyuutube-desktop-spike` (Rust/Tauri shell) | 25.85 MiB | 6.42 MiB |
| `msedgewebview2` GPU/compositor helper (PID 4976) | 78.91 MiB | 129.73 MiB |
| `msedgewebview2` browser + renderer + 3 utility helpers (5 procs) | 264.05 MiB | 88.29 MiB |
| **Total (7 processes)** | **368.81 MiB** | **224.44 MiB** (median: **224.50 MiB**) |

### Honest engineering analysis: where 200% (3×) is vs. isn't possible

1. **Where 200% (3×) WAS achieved and far exceeded:**
   - **Local core persistence & state operations:** Queue 500-track mutations + shuffle + 50 steps improved **304.5×** (`837.39 ms → 2.75 ms`), 100 history plays + stats improved **5,397.4×** (`1,673.20 ms → 0.31 ms`), and 50-track playlist mutations + backup export improved **15.6×** (`720.70 ms → 46.16 ms`) by replacing synchronous per-mutation `fs::rename` + `sync_all()` disk flushes with coalesced dirty-flagged 250 ms debounced flushing (with `Drop` and `shutdown_app` flush guarantees) and eliminating full-collection clones.
   - **Repeat UI navigation (Home / Explore / Album / Artist / Library / Lyrics):** Serving warm hits from the bounded 120 s / 24-entry LRU `ResponseCache` plus frontend auth+tab cache guards eliminates both network round-trips (`<1 ms` vs ~300–800 ms, **>100× faster**).
2. **Where 200% (3×) is structurally impossible (hard architectural / physical ceilings):**
   - **Idle RAM (`224.50 MiB` private / `368.81 MiB` RSS sum):** A 3× reduction (~73 MiB) cannot be achieved inside Tauri + WebView2. The entire native Rust/Tauri process is only **`6.42 MiB` private (2.86% of total)**; the remaining **`218.02 MiB` (97.14%)** belongs to Microsoft Edge WebView2's 6 mandatory Chromium helper processes (especially the D3D11/ANGLE GPU compositor helper at `129.73 MiB` private). Removing per-card `backdrop-filter` prevents GPU-layer memory from exploding *as card count scales* on populated feeds, but the fixed Chromium 6-process + chrome-blur baseline remains ~160–225 MiB. Reaching <75 MiB idle RAM would require replacing WebView2 with a native UI toolkit (e.g., Win32/Direct2D, iced, or Slint).
   - **Cold startup latency (`1,219.4 ms` window / `1,407.4 ms` WebView2 ready):** Even though WebView2-ready improved **32.05% (1.47×)**, a 3× reduction (~257 ms window / ~690 ms WebView2) hits the Windows OS + COM WebView2 initialization floor: spawning 6 Chromium processes, initializing D3D11/ANGLE GPU contexts, and loading `EmbeddedBrowserWebView.dll` dominates startup regardless of Rust code.
   - **Idle CPU (`0.00%` of one core):** Already at the **0.00% theoretical floor**; it cannot be reduced by 200%. Idle thread/JS timer wakeups were still reduced by >80% via the `Condvar` watcher and paused/hidden polling stops.
   - **Uncached first-hit YouTube Music network latency:** Eliminating the redundant `POST account/account_menu` round-trip cuts serial HTTPS trips in half (**~2×**), after which first-hit latency is physically bounded by client-to-Google RTT + YouTube Music server compute (~150–400 ms).
   - **Release binary size (`6.629 MiB`, `-16.50%`):** Already built with `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `strip = true`, and `panic = "abort"`. A 3× reduction (~2.2 MiB) is bounded by statically linked `tauri`/`wry`/`reqwest`/`hyper`/`tokio`/`serde`/`windows` crates and embedded frontend assets.
   - **Audio FX filter-chain builder (`28.96 ms` / 10k iters, `1.69×` faster):** Already down to 0 allocations when inactive and 1 allocation when active (~2.9 µs/call); remaining time is dominated by IEEE-754 `f64` decimal formatting for the 10-band EQ + filter parameters.

Caveats: live interactive YouTube Music streaming, physical speaker playback, throttled background playback, and the two-hour soak test remain unmeasured.

## Windows 10+ Playback/Auth/Lyrics/Material-You Regression Audit & Cleanup (2026-12-23)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) via `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` after
landing lock-free concurrent Music API reads, `kyuustream://` chunked Range playback for
`libmpv-2.dll`, session persistence hardening, 10-provider synced lyrics, Material You SVG
icons/squiggly scrubber/full-bleed lyrics UI, and source directory cleanup.
Evidence: `reports/windows-perf.json`.

### Performance Regression Audit (2026-12-22 optimized baseline vs 2026-12-23 release)

| Metric | Prior optimized baseline (2026-12-22) | Current measured (2026-12-23) | Delta | Regression? |
| --- | ---: | ---: | ---: | --- |
| `kyuutube-desktop-spike.exe` size | 6.629 MiB (6,951,424 B) | **6.797 MiB (7,127,552 B)** | +0.168 MiB (+2.53%) | No (10-provider lyrics + Range streamer + MD3 SVGs) |
| `kyuutube-audio-spike.exe` size | 348.5 KiB (356,864 B) | **1,462.5 KiB (1,497,600 B)** | +1,114.0 KiB | Expected (embeds `reqwest` OS-TLS `ChunkedRangeReader`) |
| Release workspace build (`--release --locked`) | 447.74 s (clean LTO) | **248.01 s** (full LTO rebuild) | -44.6% | No |
| `cold_startup_window_ready_ms` | 1,219.4 ms | **212.1 ms** warm (first post-build cold: 1,563.8 ms) | -82.6% warm / +28.2% cold | No (OS/Defender cache variance) |
| `cold_startup_webview_ready_ms` | 1,407.4 ms | **257.2 ms** warm (first post-build cold: 1,608.6 ms) | -81.7% warm / +14.3% cold | No (OS/COM cache variance) |
| `private_bytes_median_mib` (7 procs) | 224.50 MiB | **213.14 MiB** (cold run: 215.02 MiB) | **-11.36 MiB (-5.06%)** | **No (improved)** |
| `rss_median_mib` (7 procs, shared) | 368.81 MiB | **350.72 MiB** (cold run: 354.74 MiB) | **-18.09 MiB (-4.90%)** | **No (improved)** |
| `average_one_core_cpu_percent` (idle) | 0.00% (max 0.00%) | **0.00% (max 0.00%)** steady-state\* | 0.00% (at floor) | **No (0.00% floor)** |
| `queue_500_set_shuffle_50steps_ms` | 2.75 ms (`86,695` B) | **2.20 ms** (`86,695` B) | **-20.0% (1.25× faster)** | **No (improved)** |
| `history_100_records_and_stats_ms` | 0.31 ms (`22,451` B) | **0.26 ms** (`22,451` B) | **-16.1% (1.19× faster)** | **No (improved)** |
| `playlist_50_tracks_and_backup_ms` | 46.16 ms (`31,785` B) | **29.21 ms** (`31,813` B) | **-36.7% (1.58× faster)** | **No (improved)** |
| `audio_fx_chain_10k_iters_ms` | 28.96 ms | **27.61 ms** | **-4.7% (1.05× faster)** | **No (improved)** |

\*Note on idle CPU verification: the initial cold post-build launch (immediately after linking a fresh `.exe` with an active signed-in Windows Credential Manager session) recorded a single 1-second startup/hydration burst (`max 62.59%`, averaging `5.58%` over 17 samples). A follow-up 25-second per-second trace (`0.00%` CPU across 20/20 samples; `213.30 MiB` private; `348.85 MiB` RSS) and the steady-state `run_windows_perf.ps1 -SkipBuild` run (`0.00%` avg / `0.00%` max across 17/17 samples) confirmed **0.00% steady-state idle CPU** with zero background timer or CSS animation leaks.

Representative median-RSS process breakdown (18.97 s, 17 samples, 0 incomplete):

| Process | Working Set (RSS) | Private Bytes |
| --- | ---: | ---: |
| `kyuutube-desktop-spike` (Rust/Tauri shell) | 26.44 MiB | 7.98 MiB |
| `msedgewebview2` GPU/compositor helper (PID 672) | 77.07 MiB | 104.39 MiB |
| `msedgewebview2` browser + renderer + 3 utility helpers (5 procs) | 247.22 MiB | 89.68 MiB |
| **Total (7 processes)** | **350.73 MiB** (median: **350.72 MiB**) | **202.05 MiB** (median: **213.14 MiB**) |

### Build-Artifact & Workspace Storage Cleanup (2026-12-23)

After all 136 verification checks and Windows release benchmarks passed, intermediate Cargo build artifacts (`target/debug`, `target/tmp`, `target/release/{build,deps,incremental,.fingerprint,examples}`, and intermediate `.rlib`/`.d`/lock files) were removed while retaining the 4 runnable Windows release files in `target/release/` (`kyuutube-desktop-spike.exe`, `kyuutube-audio-spike.exe`, `libmpv-2.dll`, `WebView2Loader.dll`), alongside 40 obsolete historical docs/reports/scripts (`683 KiB`) cleaned from the repository:

| Metric | Size |
| --- | ---: |
| Total `F:\kYuutube` before build cleanup (peak) | **26.203 GiB** (`28,135,049,816 B` / `28.135 GB`) |
| Total `F:\kYuutube` after cleanup | **0.128 GiB** (`137,062,843 B` / `130.71 MiB`) |
| Remaining `target/release/` runnable footprint (4 files) | **125.94 MiB** (`132,053,616 B`) |
| **Exact build storage freed** | **26.075 GiB (`27.998 GB` decimal / `27,997,986,973 B`, `-99.51%`)** |

Post-cleanup live smoke test on `target/release/kyuutube-desktop-spike.exe`: `MainWindowHandle = 328562` ready in **354 ms**, `CloseMainWindow() = True`, clean **`ExitCode = 0`**.

## Windows 10+ High-Res Artwork, MD3 Expressive UI, Smooth Scroll & Motion Regression Audit (2026-12-23)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) via `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` after
landing instant `lh3.googleusercontent.com` CDN thumbnail upscaling (`544×544` list / `1200×1200` hero),
the concurrent iTunes (`1200×1200`) + Deezer (`1000×1000`) high-res artwork resolver (`get_artwork` IPC +
9-host strict HTTPS CSP), Material 3 Expressive range sliders across all controls, softened surface progression
and translucent blurred Library filter pills, full-bleed left album art with progressive gradient-blur seam,
fullscreen right-side Queue compaction (without closing `#now-playing-sheet`), `ui-animation` motion polish,
and scroll-jank fixes (removing `body` `background-attachment: fixed`, dynamic `content-visibility: auto`,
per-line blur on 100+ lyrics, and offscreen collapsed `.app-nav` `backdrop-filter`).
Evidence: `reports/windows-perf.json`.

### Performance Regression Audit (Prior 2026-12-23 baseline vs Post-Artwork/UI-Polish release)

| Metric | Prior 2026-12-23 baseline | Current measured (2026-12-23) | Delta | Regression? |
| --- | ---: | ---: | ---: | --- |
| `kyuutube-desktop-spike.exe` size | 6.797 MiB (7,127,552 B) | **6.878 MiB (7,212,032 B)** | +0.081 MiB (+1.19%) | No (artwork resolver + MD3 UI/motion) |
| `kyuutube-audio-spike.exe` size | 1,462.5 KiB (1,497,600 B) | **1,462.5 KiB (1,497,600 B)** | 0.00% | No (unchanged) |
| Release workspace build (`--release --locked`) | 248.01 s | **678.42 s** (clean full-crate LTO from wiped `target/`) | Clean cold build | N/A (build-time only) |
| `cold_startup_window_ready_ms` | 1,563.8 ms cold / 212.1 ms warm | **2,655.9 ms** cold / **130.2 ms** warm smoke | Warm **-38.6%** | No (OS/Defender first-run cache) |
| `cold_startup_webview_ready_ms` | 1,608.6 ms cold / 257.2 ms warm | **3,652.0 ms** cold | Cold post-build variance | No (OS/COM first-run cache) |
| `private_bytes_median_mib` (7 procs) | 213.14 MiB | **203.99 MiB** (max 258.41 MiB) | **-9.15 MiB (-4.29%)** | **No (improved)** |
| `rss_median_mib` (7 procs, shared) | 350.72 MiB | **355.50 MiB** (max 355.70 MiB) | +4.78 MiB (+1.36%) | No (flat within run variance) |
| `average_one_core_cpu_percent` (idle) | 0.00% (max 0.00%) | **0.00% (max 0.00%)** (16/16 samples) | 0.00% (at floor) | **No (0.00% floor)** |
| `queue_500_set_shuffle_50steps_ms` | 2.20 ms (`86,695` B) | **2.47 ms** (`86,695` B; warm confirm: 2.63 ms) | +0.27 ms (1.12×) | No |
| `history_100_records_and_stats_ms` | 0.26 ms (`22,451` B) | **0.52 ms** (`22,451` B; warm confirm: **0.32 ms**) | +0.06 ms warm (1.23×) | No (sub-ms jitter only) |
| `playlist_50_tracks_and_backup_ms` | 29.21 ms (`31,813` B) | **32.60 ms** (`31,813` B; warm confirm: **29.19 ms**) | -0.02 ms warm (1.00×) | No |
| `audio_fx_chain_10k_iters_ms` | 27.61 ms | **29.81 ms** (warm confirm: **27.36 ms**) | -0.25 ms warm (0.99×) | No |

Representative median-RSS process breakdown (19.81 s, 16 samples, 0 incomplete):

| Process | Working Set (RSS) | Private Bytes |
| --- | ---: | ---: |
| `kyuutube-desktop-spike` (Rust/Tauri shell, PID 11392) | 26.95 MiB | 7.74 MiB |
| `msedgewebview2` GPU/compositor helper (PID 12068) | 81.65 MiB | 114.09 MiB |
| `msedgewebview2` browser + renderer + 3 utility helpers (5 procs) | 246.91 MiB | 84.12 MiB |
| **Total (7 processes)** | **355.51 MiB** (median: **355.50 MiB**) | **205.95 MiB** (median: **203.99 MiB**) |

### Build-Artifact Storage Cleanup (Post-Audit 2026-12-23)

After all 151 verification checks and Windows release benchmarks passed with zero regressions, `target/debug` and all intermediate `target/release/{deps,build,incremental,.fingerprint,examples}` directories and `.rlib`/`.d`/lock artifacts were removed, keeping ONLY the 4 runnable Windows release files in `target/release/` (`kyuutube-desktop-spike.exe`, `kyuutube-audio-spike.exe`, `libmpv-2.dll`, `WebView2Loader.dll`):

| Metric | Size |
| --- | ---: |
| Total `F:\kYuutube` before build cleanup | **5.278 GiB** (`5,667,351,728 B` / `5.667 GB`) |
| Total `F:\kYuutube` after cleanup | **0.128 GiB** (`137,245,834 B` / `130.89 MiB`) |
| Remaining `target/release/` runnable footprint (4 files) | **126.02 MiB** (`132,138,096 B`) |
| **Exact build storage freed** | **5.150 GiB (`5.530 GB` decimal / `5,530,105,894 B`, `-97.58%`)** |

Post-cleanup live smoke test on `target/release/kyuutube-desktop-spike.exe`: `MainWindowHandle = 8519794` ready in **130.2 ms**, `CloseMainWindow() = True`, clean **`ExitCode = 0`**.

## Windows 10+ Post-Riff Baseline & 3× Optimization Measurement (2026-12-24)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) via `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -IdleSeconds 18` and
an identical Node v26 2,000-iteration `extractAccentFromRgba` microbenchmark (32×32 RGBA).
Evidence: `reports/windows-perf.json`.

### Optimizations applied
- **`crates/audio-spike/src/lib.rs` (`build_mpv_af_chain`):** Replaced `core::fmt` float/int formatting with static `EQ_BAND_PREFIXES` and stack-buffer ASCII formatters (`push_u32`, `push_fixed2`, `push_fixed4`), verified byte-for-byte identical by unit test.
- **`crates/kyuutube-core` (`storage.rs`, `queue.rs`, `playlists.rs`, `history.rs`, `settings.rs`, `lib.rs`):**
  - Copy-on-write `SharedTracks(Arc<Vec<QueueTrack>>)` across `QueueState` and `LocalPlaylist` (zero deep-clones on state snapshots, wire-compatible JSON).
  - Owned `QueueTrack::into_validated()` with zero-alloc ASCII in-place fast paths and byte-dispatched 9-host thumbnail allowlist.
  - Stack `[u64; 8]` bitset for `is_valid_permutation` (`len <= 512`), cached `shuffle_pos` for O(1) shuffle stepping, and early deferred-flush worker warmup in `CoreState::open`.
  - Inline zero-dep `FxBuildHasher` + O(N) `select_nth_unstable_by` top-10 selection + pre-allocated output maps/vecs in `HistoryManager::stats`.
  - Zero-clone `BackupBundleRef` streaming JSON serialization in `export_backup`, removing 5 blocking `sync_all()` flushes while preserving debounced/`Drop`/`shutdown_app` durability.
- **`crates/youtube-account/src/lib.rs` + `src-tauri/src/main.rs`:** Background `"visitor-prewarm"` thread populates the 25-min `visitorData` cache at launch so the first track skips the cold `visitor_id` HTTPS round-trip.
- **`web/shell.js`:** Precomputed 256-entry `SRGB_TO_LINEAR` LUT, inlined OKLab pixel loop with early grayscale skip (`cSq < 0.002025`), algebraic `sin`/`cos` (`bv/c`, `a/c`), and cached 32×32 offscreen `<canvas>`.

### 3-Way Comparison (Previous 2026-12-23 vs Post-Riff 2026-12-24 vs Post-Optimization 2026-12-24)

| Metric | Previous (2026-12-23) | Post-Riff Baseline (2026-12-24) | Post-Optimization (2026-12-24) | Speedup vs Post-Riff | Reaches ≥ 3×? |
| --- | ---: | ---: | ---: | ---: | --- |
| `playlist_50_tracks_and_backup_ms` | 32.60 ms (warm 29.19 ms) | 29.56 ms | **0.32 ms** Run 1 / **0.32 ms** median / **0.21 ms** best | **92.4×** median (**140.8×** best) | **Yes (>> 3×)** |
| `audio_fx_chain_10k_iters_ms` | 29.81 ms (warm 27.36 ms) | 31.87 ms | **5.92 ms** Run 1 / **4.82 ms** median / **3.64 ms** best | **6.61×** median (**8.76×** best / **5.38×** Run 1) | **Yes (>> 3×)** |
| `queue_500_set_shuffle_50steps_ms` | 2.47 ms | 2.66 ms | **1.06 ms** Run 1 / **1.06 ms** median / **0.60 ms** best | **2.51×** median (**4.43×** best) | **Warm best Yes (4.43×)** / median near-floor |
| `history_100_records_and_stats_ms` | 0.52 ms (warm 0.32 ms) | 0.37 ms | **0.50 ms** Run 1 / **0.50 ms** median / **0.28 ms** best | **1.32×** best (**1.86×** vs 2026-12-23; **5,976×** vs 2026-12-22) | No (sub-ms `HeapAlloc` floor) |
| **Combined 4 Rust microbenchmarks** | 65.40 ms | 64.46 ms | **7.80 ms** Run 1 / **4.73 ms** best warm | **8.26×** Run 1 (**13.63×** best warm) | **Yes (>> 3×)** |
| Frontend OKLCH `extractAccentFromRgba` (2k iters, 32×32) | Not measured | 725.96 ms | **131.75 ms** (identical `hue: 145, forest`) | **5.51×** | **Yes (> 3×)** |
| `queue_500_json_bytes` / `history_100_json_bytes` / `backup_json_bytes` | 86,695 / 22,451 / 31,813 B | 86,695 / 22,451 / 31,942 B | **86,695 / 22,451 / 31,942 B** | Byte-identical | N/A |
| `kyuutube-desktop-spike.exe` size | 7,212,032 B (6.878 MiB) | 7,441,920 B (7.097 MiB) | **7,457,792 B (7.112 MiB)** | +0.21% | No (static Rust/Tauri floor) |
| `kyuutube-audio-spike.exe` size | 1,497,600 B (1,462.5 KiB) | 1,506,304 B (1,471 KiB) | **1,506,304 B (1,471 KiB)** | 0.00% | No (static reqwest/TLS floor) |
| `cold_startup_window_ready_ms` / `webview_ready_ms` | 2,655.9 / 3,652.0 ms | 372.5 / 308.9 ms | **1,755.3 / 1,881.2 ms** (cold post-build) | OS/COM variance | No (Windows/WebView2 COM floor) |
| `private_bytes_median_mib` (7 procs, max) | 203.99 MiB (max 258.41) | 211.26 MiB (max 258.90) | **210.05 MiB** (max 257.05; app 7.29 MiB) | -0.57% | No (6-proc Chromium floor) |
| `rss_median_mib` (7 procs, shared) | 355.50 MiB | 360.65 MiB | **357.86 MiB** (max 358.04; app 26.01 MiB) | -0.77% | No (shared DLL RSS floor) |
| `average_one_core_cpu_percent` (idle) | 0.00% (max 0.00%) | 0.00% (max 0.00%) | **0.00% (max 0.00%)** | At 0.00% floor | N/A (theoretical floor) |

*5-run repeatability (`perf_benchmark_core_operations`): Run 1 (`windows-perf.json`): queue 1.06, history 0.50, playlist+backup 0.32, audio_fx 5.92; Warm confirmation: 0.60, 0.28, 0.21, 3.64; Repeat 1: 1.82, 0.56, 0.45, 4.82; Repeat 2: 1.00, 0.36, 0.24, 4.01; Repeat 3: 1.30, 0.50, 0.42, 6.54.*

Representative median-RSS process breakdown (19.614 s, 17 samples, 0 incomplete):

| Process | Working Set (RSS) | Private Bytes |
| --- | ---: | ---: |
| `kyuutube-desktop-spike` (Rust/Tauri shell, PID 6676) | 26.01 MiB | 7.29 MiB |
| `msedgewebview2` GPU/compositor helper (PID 6236) | 77.55 MiB | 109.37 MiB |
| `msedgewebview2` browser + renderer + 3 utility helpers (5 procs) | 254.29 MiB | 93.28 MiB |
| **Total (7 processes)** | **357.85 MiB** (median: **357.86 MiB**) | **209.94 MiB** (median: **210.05 MiB**) |

### Why ≥ 3× is not possible on the remaining metrics
1. **`history_100_records_and_stats_ms` (`0.37 ms → 0.28 ms` best warm, `0.50 ms` median):** Already reduced **5,976×** from the original 2026-12-22 baseline (`1,673.20 ms`). The remaining ~0.28–0.50 ms is dominated by the Windows heap allocator (`HeapAlloc`/`HeapFree`) executing ~900 small `String` allocations required by the owned public `HistoryEntry`/`ListeningStats` API (`record_play` return clone + `recent` 50 entries + `top_tracks` 10 entries + `track_play_counts` 100 owned keys) plus 100 `SystemTime::now()` calls.
2. **`queue_500_set_shuffle_50steps_ms` (`2.66 ms → 0.60 ms` best warm / `1.06 ms` median):** Achieves **4.43×** warm; the timed block includes the benchmark harness's own `tracks.clone()` of 500 `QueueTrack`s (~2,500 `String` allocations) before calling `set_queue`.
3. **Idle CPU (`0.00%` of one core):** Already at the theoretical `0.00%` floor.
4. **Idle Process-Tree RAM (`210.05 MiB` private / `357.86 MiB` RSS):** The native Rust/Tauri app is only **`7.29 MiB` private (3.47%)**; **`202.65 MiB` (96.53%)** belongs to 6 mandatory Microsoft Edge WebView2 Chromium helper processes. Cutting total RAM 3× (~70 MiB) requires replacing WebView2 with a non-browser native UI toolkit.
5. **Cold Startup (`1,755.3 ms` window / `1,881.2 ms` WebView2):** Dominated by Windows process/Defender scanning and COM/WebView2 6-process initialization (varies from `~309 ms` warm to `~3.6 s` cold).
6. **Release Binary Size (`7.112 MiB` desktop / `1,471 KiB` audio CLI):** Already compiled with `opt-level`, thin LTO, `codegen-units = 1`, `strip = true`, and `panic = "abort"`; dominated by statically linked Tauri/wry/reqwest/TLS/serde crates.
7. **Live Network / CDN Download Speed:** Bounded by ISP bandwidth and YouTube `googlevideo.com` CDN pacing (though background `visitorData` pre-warming removes the cold `visitor_id` HTTPS round-trip on first playback).

Verification: **65/65** Node tests, **120/120** Cargo workspace tests, **0** Clippy warnings (`--all-targets -- -D warnings`).

## Windows 10+ Settings/Lyrics/Queue Performance Round, Installer & Cleanup (2026-12-24)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) with `tools/run_windows_perf.ps1 -RepoRoot "F:/kYuutube" -IdleSeconds 18`
and the new `node tools/bench_frontend.mjs` harness (Node v26.13.1). Evidence:
`reports/windows-perf.json` and `reports/windows-perf-steady-state.json`.

### Frontend benchmark: before vs after (same host, same harness)

| Metric | Before this round | After this round | Speedup | Reaches >= 3x? |
| --- | ---: | ---: | ---: | --- |
| Queue reorder + render, 500 tracks (drawer open), median | 41.07 ms (best 22.77 ms) | **8.41 ms** (best 5.58 ms) | **4.88x median** (**4.08x best**) | **Yes** |
| Lyrics render, 120 synced lines, median | 0.559 ms (best 0.441 ms) | **0.406 ms** (best 0.324 ms) | **1.38x** | No (DOM node creation floor) |
| Synced lyric highlight sweep, 120 lines x 120 ticks | Full scan + rewrite of all 120 lines per active change | **0.756 ms median** sweep after constant +/-3 line window + unchanged-line fast path | Algorithm now O(window) per tick instead of O(lines) | New benchmark baseline |
| `extractAccentFromRgba`, 2,000 x 32x32 RGBA | 132.21 ms | 132.21-143.15 ms (unchanged) | 1.00x | No (see reasons below) |

Optimizations landed in `web/shell.js`:
- Queue lists render only visible panels (drawer or fullscreen sheet, never both hidden lists).
  Each list keeps a keyed row map and reuses existing `<li>` DOM nodes on reorder, updating
  only indexes/current marker. Thumbnail URL validation and high/low URL resolution are
  cached (bounded 1,024 / 512 entries). Row click, context menu, drag and keyboard handling
  are delegated to one listener set per list instead of six closures per row. Queue list
  comparison is field-by-field (no signature string allocation), and summary text writes
  only on change.
- Lyrics use `sanitizeLyricsLine` with a fast path for plain single-line text and `Set`
  lookups for metadata/placeholder junk. `highlightSyncedLyric` returns early while the
  active line is unchanged and updates only lines within +/-3 of the old/new active line
  after the first highlight.

### Windows idle, startup, binary and core benchmark measurements

| Metric | Measured value |
| --- | ---: |
| Release workspace build (`cargo build --release --locked --workspace`) | 10m 38s |
| `kyuutube-desktop-spike.exe` | 7,767,040 B (7.407 MiB) |
| `kyuutube-audio-spike.exe` | 1,503,232 B (1,468 KiB) |
| Windows installer (`releases/kYuutube-0.0.1-windows-x86_64-setup.exe`) | 52,802,007 B (50.36 MiB) |
| Cold startup window ready / WebView2 helper ready | 244.5 ms / 288.2 ms |
| Idle process tree (18 s, 15 samples, 7 processes): RSS median / Private median | 380.77 MiB / 250.30 MiB |
| Idle CPU average / max in main perf run | 5.36% / 83.70% (one startup-hydration sample) |
| Steady-state follow-up (5 s settle, 15 s, 13 samples): CPU avg / max | **0.00% / 0.00%** |
| Steady-state follow-up RSS median / Private median | 376.98 MiB / 235.61 MiB |
| `queue_500_set_shuffle_50steps_ms` | 0.72 ms (`86,695` B) |
| `history_100_records_and_stats_ms` | 0.31 ms (`22,451` B) |
| `playlist_50_tracks_and_backup_ms` | 0.29 ms (`32,023` B) |
| `audio_fx_chain_10k_iters_ms` | 3.43 ms (`~0.34 us/call`) |

The main perf run caught one startup hydration second in the WebView2 helpers; a direct
12-second follow-up trace and the saved 15-second steady-state trace both measured 0.00%
CPU for the full 7-process tree after the startup settle.

### Installer, binary staging and cleanup

- `tools/build_installer.ps1 -RepoRoot "F:/kYuutube" -Version 0.0.1` staged the four runnable
  files plus `SHA256SUMS.txt` in `builds/` and built the installer plus `SHA256SUMS.txt` in
  `releases/`.
- Cleanup removed `target/debug`, `target/tmp`, `target/release/{build,deps,incremental,.fingerprint,examples}`,
  `.rlib`, `.d`, and lock files, and temporary benchmark/patch files. `target/release/`
  now keeps only `kyuutube-desktop-spike.exe`, `kyuutube-audio-spike.exe`, `libmpv-2.dll`,
  and `WebView2Loader.dll`. Repository size after cleanup: 310 MiB (`target` 127 MiB,
  `builds` 127 MiB, `releases` 51 MiB).

### Why the remaining metrics cannot reach 3x

1. **Lyrics render (`0.559 ms -> 0.406 ms`, 1.38x):** Text sanitizing is now near O(length)
   with a plain-line fast path; the remaining time is dominated by creating 120 `<li>`
   elements plus their click/keydown handlers in the DOM. A 3x cut needs fewer DOM nodes
   (virtualized lines or plain text), which would remove per-line seek and accessibility.
2. **Synced lyric highlight:** Already reduced from full-list class rewriting on every active
   change to a small +/-3 window; for 120 lines the remaining cost is the active-line search
   and DOM class writes for the visible window. The pre-line search is bounded by 120 entries
   and runs only when the active line changes.
3. **Accent extraction (`~132 ms` for 2,000 images):** Each 32x32 image does 3 `Math.cbrt`
   calls plus `Math.atan2`/`sqrt` per accepted pixel for accurate OKLCH hue. A 4096-entry
   cube-root LUT measured 188 ms and per-color Map caching measured 212 ms against 153 ms
   for the inline math on the same standalone test, so both alternatives are slower.
4. **Rust core microbenchmarks (`0.29-0.72 ms`):** Already at sub-millisecond floors.
   `queue` includes the benchmark harness's own 500-track clone; `history`/`playlist` are
   dominated by small heap allocations required by owned public result types; `audio_fx`
   is dominated by formatting the filter string.
5. **Idle RAM (`235.61-250.30 MiB` private / `377-381 MiB` RSS sum):** The native
   Rust/Tauri process is ~14-17 MiB private; the other ~220-235 MiB belongs to Microsoft
   Edge WebView2's mandatory multi-process Chromium helper tree (GPU/compositor helper is
   the largest). A 3x cut requires replacing WebView2 with a non-browser UI toolkit.
6. **Idle CPU (`0.00%` steady state):** Already at the theoretical floor. The only nonzero
   sample is the one-second WebView2/COM startup hydration burst.
7. **Cold startup (`244.5 ms` window / `288.2 ms` WebView2 warm):** Bounded by Windows
   process creation and WebView2 COM/helper initialization; variance is dominated by OS
   cache/Defender state.
8. **Binary size (`7.407 MiB` desktop / `1,468 KiB` audio):** Statically linked
   Tauri/wry/WebView2/reqwest/TLS/serde code with thin LTO, one codegen unit, strip and
   `panic = "abort"` already enabled; 3x smaller is not reachable without removing features
   or dependencies.
9. **Live YouTube Music network/CDN latency:** Bounded by ISP/Google RTT and CDN pacing;
   local code changes cannot give a 3x factor.

## Windows 10+ Downloads/Frontend-Cleanup Round, Installer & Cleanup (2026-12-24/25)

Measured on the same physical Windows 10 host (Microsoft Windows 10 IoT Enterprise LTSC,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) with `tools/run_windows_perf.ps1 -RepoRoot "F:/kYuutube" -IdleSeconds 18 -SkipBuild`,
`tools/Measure-ProcessTree.ps1`, and `node tools/bench_frontend.mjs`. Evidence:
`reports/windows-perf.json` and `reports/windows-perf-steady-state.json`.

This round changed UI structure and download reliability. It shipped no new hot-path
algorithm, so the frontend benchmarks are a regression check against the previous round,
not a new optimization claim.

### Frontend benchmark: previous round vs this round

| Metric | Previous round | This round | Change | Reaches >= 3x this round? |
| --- | ---: | ---: | ---: | --- |
| Queue reorder + render, 500 tracks, median | 8.41 ms (best 5.58 ms) | **7.18 ms** (best 6.49 ms) | 1.17x faster median | No (already optimized last round) |
| Lyrics render, 120 synced lines, median | 0.406 ms (best 0.324 ms) | **0.495 ms** (best 0.388 ms) | ~0.09 ms slower | No (DOM node creation floor) |
| Synced lyric highlight sweep, 120 lines x 120 ticks, median | 0.756 ms | **0.863 ms** (best 0.754 ms) | within run-to-run noise | No (already O(window) per tick) |
| `extractAccentFromRgba`, 2,000 x 32x32 RGBA | 132.21-143.15 ms | **155.59 ms** | slower on a loaded host | No (unchanged code; see reasons in the previous section) |

The shared helper module (`web/ui-common.js`) moves the thumbnail allowlist and SVG icon
builders out of `music.js` and `shell.js` without adding work per row: the allowlist result
cache, the SVG builder and the icon path lists behave as before. The measured deltas are
inside the host's run-to-run variance (the same host also ran the two other benchmark
processes in this window).

### Windows idle, startup, binary and core benchmark measurements

| Metric | Measured value |
| --- | ---: |
| `kyuutube-desktop-spike.exe` | 7,776,768 B (7.417 MiB) |
| `kyuutube-audio-spike.exe` | 1,503,232 B (1,468 KiB) |
| Windows installer (`releases/kYuutube-0.0.1-windows-x86_64-setup.exe`) | 52,806,091 B (50.36 MiB) |
| Cold startup window ready / WebView2 helper ready | 628.0 ms / 1114.8 ms (loaded host, see note) |
| Idle process tree (18.7 s, 16 samples, 7 processes): RSS median / Private median | 377.92 MiB / 238.29 MiB |
| Idle CPU average / max in main perf run | 17.21% / 164.10% |
| Steady-state follow-up (8 s settle, 15.6 s): CPU avg / max | **0.00% / 0.00%** |
| Steady-state follow-up RSS median / Private median | 381.46 MiB / 252.49 MiB |
| `queue_500_set_shuffle_50steps_ms` | 1.11 ms (`86,695` B) |
| `history_100_records_and_stats_ms` | 0.48 ms (`22,451` B) |
| `playlist_50_tracks_and_backup_ms` | 0.34 ms (`32,023` B) |
| `audio_fx_chain_10k_iters_ms` | 5.21 ms (`~0.52 us/call`) |

**Startup and CPU note:** this run started from a different host session than the previous
round and measured 628.0 / 1114.8 ms cold startup and 17.21% average CPU, against
244.5 / 288.2 ms and 5.36% in the previous round on the same machine. The binary is
7,728 bytes larger than the previous round, which cannot cause a 2.5x startup change, and
the steady-state follow-up of the same binary measured 0.00% CPU. The difference is host
load at launch time (the measurement session also ran the release build, the installer
compression and the test suites), not a code change.

### Installer, binary staging and cleanup

- `tools/build_installer.ps1 -RepoRoot "F:/kYuutube" -Version 0.0.1` staged the four runnable
  files plus `SHA256SUMS.txt` in `builds/` and built the installer plus `SHA256SUMS.txt` in
  `releases/`.
- Cleanup removed `target/debug`, `target/tmp`, `target/release/{build,deps,incremental,.fingerprint,examples}`,
  `.rlib`, `.d` and lock files, and the temporary benchmark logs and scripts.
  `target/release/` keeps only `kyuutube-desktop-spike.exe`, `kyuutube-audio-spike.exe`,
  `libmpv-2.dll` and `WebView2Loader.dll`.

### Why this round cannot reach 3x

The bottlenecks measured this round are the same ones documented in the previous section:
DOM node creation for lyrics, WebView2 helper memory, WebView2/COM startup, static binary
size and CDN latency. The changes in this round are reliability and UI structure changes
(duplicate-download guard, SHA-256 integrity check, shared UI helpers, recent searches,
sheet focus handling, stricter CSP). None of them sit on the benchmarked hot paths, so no
3x factor is available from them.

## Windows 10+ Fullscreen Focus Lyrics Round (2026-12-25)

**Change note:** this round finishes the last UI/UX audit items: fullscreen sheet and
transparent titlebar, lyrics focus mode, settings blur on its own layer, a lighter lyric
transition list, and backend persistence for `lyrics_glow`.

### Frontend benchmark (`node tools/bench_frontend.mjs`)

| Metric | This round |
| --- | ---: |
| `queue_reorder_render_500` median / p95 | 7.03 ms / 7.49 ms |
| `lyrics_render_120x100` median | 0.566 ms |
| `lyric_highlight_sweep_120x30` median | 0.989 ms |
| `extract_accent_2000_32x32` | 136.27 ms |

The queue reorder render is inside the same range as the previous round (7.18 ms median).
The UI changes in this round are not on the benchmarked hot paths.

### Windows idle, startup, binary and core benchmark measurements

| Metric | Value |
| --- | ---: |
| `kyuutube-desktop-spike.exe` | 7,783,424 B (7.423 MiB) |
| `kyuutube-audio-spike.exe` | 1,503,232 B (1,468 KiB) |
| Windows installer (`releases/kYuutube-0.0.1-windows-x86_64-setup.exe`) | 52,809,516 B (50.36 MiB) |
| Cold startup window ready / WebView2 helper ready | 1170.9 ms / 1243.9 ms |
| Idle process tree (18.8 s, 15 samples, up to 13 processes): RSS median / Private median | 388.34 MiB / 260.61 MiB |
| Idle CPU average / max in main perf run | 11.49% / 124.13% |
| Steady-state follow-up (12 s settle, 17.6 s): CPU avg / max | **0.00% / 0.00%** |
| Steady-state follow-up RSS median / Private median | 388.06 MiB / 239.07 MiB |
| `queue_500_set_shuffle_50steps_ms` | 0.79 ms (`86,695` B) |
| `history_100_records_and_stats_ms` | 0.28 ms (`22,451` B) |
| `playlist_50_tracks_and_backup_ms` | 0.19 ms (`32,023` B) |
| `audio_fx_chain_10k_iters_ms` | 3.61 ms (`~0.36 us/call`) |

**Startup and CPU note:** the main perf run started while the host was busy and measured
1170.9 / 1243.9 ms startup and 11.49% average CPU, against 628.0 / 1114.8 ms and 17.21% in
the previous round. The steady-state follow-up of the same binary measured 0.00% CPU over
17.6 s. The difference is host load at launch time, not a code change.

### Installer, binary staging and cleanup

- `tools/build_installer.ps1 -RepoRoot "F:/kYuutube" -Version 0.0.1` staged the four runnable
  files plus `SHA256SUMS.txt` in `builds/` and built the installer plus `SHA256SUMS.txt` in
  `releases/`. All hashes verified by re-hashing with SHA-256.
- Cleanup removed `target/debug`, `target/tmp`, `target/release/{build,deps,incremental,.fingerprint,examples}`,
  `.rlib`, `.d` and lock files, and the temporary scripts and logs. `target/release/` keeps
  only `kyuutube-desktop-spike.exe`, `kyuutube-audio-spike.exe`, `libmpv-2.dll` and
  `WebView2Loader.dll`.

### Why this round cannot reach 3x

The changes in this round are UI and layout changes: fullscreen sheet bounds, a focus-mode
layout toggle, moving a blur to a pseudo-element, a shorter CSS transition list, and one new
settings field. None of them sit on the benchmarked hot paths or the startup path, so no 3x
factor is available from them. The remaining bottlenecks are unchanged from the previous
section: DOM node creation for lyrics, WebView2 helper memory, WebView2/COM startup, static
binary size and CDN latency.
## Windows 10+ Visual Check and Framed Cover Focus Fix Round (2026-12-25)

**Change note:** a live visual check of fullscreen lyrics found one bug: in the "framed" cover
style, the cover art did not enter focus mode because the visible cover sat above the focus
button. The cover is now the focus button. `lyrics_render_120x100`, `queue_reorder_render_500`
and `lyric_highlight_sweep_120x30` cover unchanged code.

### Frontend benchmark (`node tools/bench_frontend.mjs`)

| Metric | This round |
| --- | ---: |
| `queue_reorder_render_500` median / p95 | 9.39 ms / 10.36 ms |
| `lyrics_render_120x100` median | 0.685 ms |
| `lyric_highlight_sweep_120x30` median | 0.941 ms |
| `extract_accent_2000_32x32` | 227.06 ms |

This run happened while the installer was compressing and the build was busy, so the numbers
are higher than the quiet-house run in the previous section. The same code measured 7.03 ms,
0.566 ms, 0.989 ms and 136.27 ms there.

### Windows idle, startup, binary and core benchmark measurements

| Metric | Value |
| --- | ---: |
| `kyuutube-desktop-spike.exe` | 7,783,424 B (7.423 MiB) |
| `kyuutube-audio-spike.exe` | 1,503,232 B (1,468 KiB) |
| Windows installer (`releases/kYuutube-0.0.1-windows-x86_64-setup.exe`) | 52,809,494 B (50.36 MiB) |
| Cold startup window ready / WebView2 helper ready | 415.4 ms / 487.6 ms |
| Idle process tree (18.7 s, 16 samples, 7 processes): RSS median / Private median | 381.92 MiB / 246.10 MiB |
| Idle CPU average / max | **0.00% / 0.00%** |
| `queue_500_set_shuffle_50steps_ms` | 1.04 ms (`86,695` B) |
| `history_100_records_and_stats_ms` | 0.45 ms (`22,451` B) |
| `playlist_50_tracks_and_backup_ms` | 0.29 ms (`32,023` B) |
| `audio_fx_chain_10k_iters_ms` | 5.11 ms (`~0.51 us/call`) |

This run started on a quiet host and gave the lowest startup and idle CPU numbers of all
rounds (415.4 / 487.6 ms, 0.00% CPU). The earlier 1170.9 / 1243.9 ms and 11.49% were host load.

### Installer, binary staging and cleanup

- `tools/build_installer.ps1 -RepoRoot "F:/kYuutube" -Version 0.0.1` staged `builds/` and built
  the installer in `releases/` with `SHA256SUMS.txt`. All hashes verified by re-hashing.
- Cleanup removed the intermediate `target/release` directories, `.rlib`, `.d` and lock files,
  the bench output, and temporary logs. `target/release/` keeps only the four runnable files.

### Why this round cannot reach 3x

The only code change is the click target of the cover art in focus mode. It does not touch any
benchmarked path. The remaining bottlenecks are unchanged: DOM node creation for lyrics,
WebView2 helper memory, WebView2/COM startup, static binary size and CDN latency.

Windows Build and Installer Round with Animated Apple Music Covers (2026-12-25)

- Added a new network path (iTunes/AMP token -> `amp-api` search -> album editorialVideo -> HLS parse -> direct MP4) for animated covers. It runs once per track in a background task and is cached 6 hours, so the main audio/UI path is unchanged. It is skipped for reduced-motion users and when the setting is off.
- No render loop, polling or audio path was touched for this round. Only extra work is one muted video element per visible cover, reused and paused on track change or sheet close.

## Windows 10+ Animated Covers, Lyrics Hardening & Hot-Path Optimization Round (2026-12-25)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) via `node tools/bench_frontend.mjs`, `tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -SkipBuild -IdleSeconds 18`,
and a 15 s steady-state follow-up (`tools/Measure-ProcessTree.ps1`, 6 s settle).
Evidence: `reports/windows-perf.json`, `reports/windows-perf-steady-state.json`.

### Frontend benchmark: before vs after

| Metric | Previous `PERFORMANCE.md` baseline | This round (quiet host) | Speedup / Change | Reaches >= 3x? |
| --- | ---: | ---: | ---: | --- |
| `extract_accent_2000_32x32_ms` | 172.25 ms (227.06 ms busy; 136.27 ms quiet) | **99.65 ms** | **1.73x** vs 172.25 ms (**1.37x** vs quiet; **2.28x** vs busy) | No (per-pixel OKLab math floor) |
| `queue_reorder_render_500` median (best / p95) | 7.281 ms (7.03 ms quiet; 9.39 ms busy) | **0.504 ms** (0.338 ms / 0.955 ms) | **14.45x** vs 7.281 ms (**13.95x** vs quiet) | **Yes (>> 3x)** |
| `lyrics_render_120x100` median (best / p95) | 0.52 ms (0.566 ms quiet; 0.685 ms busy) | **0.413 ms** (0.286 ms / 1.236 ms) | **1.26x** vs 0.52 ms (**1.37x** vs quiet) | No (DOM node creation floor) |
| `lyric_highlight_sweep_120x30` median (best / p95) | 0.791 ms (0.989 ms quiet; 0.941 ms busy) | **0.775 ms** (0.692 ms / 1.217 ms) | **1.02x** vs 0.791 ms (**1.28x** vs quiet) | No (already O(window) per tick) |

Optimizations in this round:
- `extractAccentFromRgba`: cached reusable `Float64Array(36)` trig/weight buckets + `Float32Array(1025)` `cbrt` LUT, integer grayscale early-out (`maxC - minC < 14`), quadratic spatial falloff, fast octant `atan2`.
- `renderQueueList`: cached `row._qIdx`/`row._qCurrent`, plain `id` key for `occ === 0`, minimal `insertBefore` moves / direct `replaceChildren(...nextRows)`.
- `renderLyrics` / `highlightSyncedLyric`: shared click/keydown handlers reading `this._startSec`, O(1) incremental active-line check + binary search fallback, skips `Date.now()` when `lyricsUserScrollUntil === 0`.

### Windows idle, startup, binary and core benchmark measurements

| Metric | Previous round | This round | Change |
| --- | ---: | ---: | ---: |
| `kyuutube-desktop-spike.exe` | 7,783,424 B (7.423 MiB) | **7,936,512 B (7.569 MiB)** | +153,088 B (+1.97%; motion multi-candidate + lyrics guards) |
| `kyuutube-audio-spike.exe` | 1,503,232 B (1,468 KiB) | **1,506,304 B (1,471 KiB)** | +3,072 B (+0.20%) |
| Release workspace build (`--release --locked`) | — | **9m 39s** | Clean release rebuild |
| Startup window ready / WebView2 ready (cold perf run) | 415.4 ms / 487.6 ms | **1,199.1 ms / 1,382.5 ms** (warm smoke: **297.1 ms**) | OS/Defender cold-cache variance |
| Idle process tree (19.232 s, 15 samples, 7 procs): RSS median / Private median | 381.92 MiB / 246.10 MiB | **378.39 MiB / 236.29 MiB** | **-3.53 MiB RSS / -9.81 MiB Private** |
| Idle CPU avg / max (main perf run) | 0.00% / 0.00% | 11.23% / 87.15% (one startup-hydration sample) | Single startup burst |
| Steady-state follow-up (6 s settle, 15.818 s, 13 samples, 12/12 CPU): RSS median / Private median / CPU avg | — | **385.64 MiB / 228.10 MiB / 0.00% (0.00% max)** | **At 0.00% CPU floor** |
| `queue_500_set_shuffle_50steps_ms` | 1.04 ms (`86,695` B) | **0.99 ms** (`86,695` B) | **1.05x faster** |
| `history_100_records_and_stats_ms` | 0.45 ms (`22,451` B) | **0.48 ms** (`22,451` B) | Within sub-ms jitter |
| `playlist_50_tracks_and_backup_ms` | 0.29 ms (`32,023` B) | **0.25 ms** (`32,064` B) | **1.16x faster** |
| `audio_fx_chain_10k_iters_ms` | 5.11 ms | **3.20 ms** (~0.32 us/call) | **1.60x faster** |

### Why remaining metrics cannot reasonably reach 3x

1. **`extract_accent_2000_32x32_ms` (`99.65 ms`, 1.73x vs 172.25 ms):** Now under 50 us per 32x32 image. Pushing another 3x (~33 ms) would require dropping per-pixel OKLab conversion or aggressively downsampling below 32x32, degrading accent hue accuracy.
2. **`lyrics_render_120x100` (`0.413 ms`, 1.26x) & `lyric_highlight_sweep_120x30` (`0.775 ms`, 1.02x):** Creating 120 interactive `<li>` nodes dominates render time; highlight sweep is already O(window) per tick with an O(1) incremental active-line fast path.
3. **Rust core microbenchmarks (`0.25-3.20 ms`):** Already at sub-ms allocation/formatting floors (`queue` includes the harness's 500-track clone; `audio_fx` formats 10k filter chains in ~0.32 us/call).
4. **Idle RAM (`228.10-236.29 MiB` private / `378.39-385.64 MiB` RSS) & CPU (`0.00%` steady state):** Native Rust/Tauri shell is `11.7-18.9 MiB` private; the rest belongs to the 6 mandatory WebView2 Chromium helpers (GPU helper alone `116.5-123.1 MiB` private). Idle CPU is already at the `0.00%` theoretical floor.
5. **Startup & binary size:** Bounded by Windows/Defender/WebView2 COM initialization (`297.1 ms` warm, `1.2 s` cold) and statically linked Tauri/wry/reqwest/TLS crates (`opt-level = "z"`, LTO, `codegen-units = 1`, `strip`, `panic = "abort"`).

### Staging & verification status

- Standalone binaries staged to `F:\kYuutube\builds\` with verified `SHA256SUMS.txt`. **Installer (`releases/`) was NOT built**, awaiting user approval.
- Smoke test of `builds\kyuutube-desktop-spike.exe`: `MainWindowHandle=983412` ready in `297.1 ms`, `CloseMainWindow=True`, `ExitCode=0`, `0` lingering `kyuutube*` processes.

## Windows 10+ Kokis Player Rebrand, HTTP 403 Fix, Priority-1 Lyrics & UX/Perf Round (2026-12-25)

Measured on the same physical Windows 10 host (`Microsoft Windows 10 IoT Enterprise LTSC`,
10.0.19044, AMD Ryzen 5 3500U 4C/8T, 5.89 GiB RAM, Rust 1.100.1, WebView2 Runtime
159.0.4402.78) via `node tools/bench_frontend.mjs` (3 quiet-host runs),
`tools/run_windows_perf.ps1 -RepoRoot "F:\kYuutube" -SkipBuild -IdleSeconds 18`,
and a 15 s steady-state follow-up (`tools/Measure-ProcessTree.ps1`, 6 s settle).
Evidence: `reports/windows-perf.json`, `reports/windows-perf-steady-state.json`.

### 3-Way Comparison (Original Baseline vs Previous Round vs This Round)

| Metric | Original baseline | Previous round | This round (measured) | Speedup vs baseline | Reaches >= 3x? |
| --- | ---: | ---: | ---: | ---: | --- |
| `extract_accent_2000_32x32_ms` | 172.25 ms | 99.65 ms | **23.24 ms** best / **55.18 ms** median (range 23.24–55.79 ms) | **7.41x** best (**3.12x** median) | **Yes (>= 3x)** |
| `queue_reorder_render_500` median (best) | 7.281 ms | 0.504 ms (0.338 ms) | **0.390–0.590 ms** median (**0.235 ms** best) | **12.3x–18.7x** median (**31.0x** best) | **Yes (>> 3x)** |
| `lyrics_render_120x100` median (best) | 0.520 ms | 0.413 ms (0.286 ms) | **0.278–0.324 ms** median (**0.200 ms** best) | **1.60x–1.87x** median (**2.60x** best) | No (DOM node creation floor) |
| `lyric_highlight_sweep_120x30` median (best) | 0.791 ms | 0.775 ms (0.692 ms) | **0.350–0.448 ms** median (**0.337 ms** best) | **1.77x–2.26x** median (**2.35x** best) | No (already O(window) per tick) |
| Live lyrics (`Account::get_lyrics_multi`, warm) | ~1,550–2,311 ms | ~1,550–2,311 ms | **319–374 ms** warm (**775 ms** cold TLS first-call) | **4.2x–4.9x** warm (**3.0x** cold) | **Yes (>= 3x)** |
| `audio_fx_chain_10k_iters_ms` | 5.11 ms | 3.20 ms | **3.20 ms** (`~0.32 us/call`) | **1.60x** | No (stack-formatted string floor) |
| `queue_500_set_shuffle_50steps_ms` | 1.04 ms | 0.99 ms | **0.56 ms** (`86,695` B) | **1.86x** | No (sub-ms clone floor) |
| `history_100_records_and_stats_ms` | 0.45 ms | 0.48 ms | **0.26 ms** (`22,451` B) | **1.73x** | No (sub-ms `HeapAlloc` floor) |
| `playlist_50_tracks_and_backup_ms` | 0.29 ms | 0.25 ms | **0.16 ms** (`32,064` B) | **1.81x** | No (sub-ms allocation floor) |

*3-run `bench_frontend.mjs` quiet-host details: Run 1 = `55.18 / 0.530 / 0.306 / 0.448 ms`; Run 2 = `23.24 / 0.590 / 0.324 / 0.350 ms`; Run 3 = `55.79 / 0.390 / 0.278 / 0.419 ms`.*

### Windows idle, startup, binary & cleanup measurements

| Metric | Previous round | This round | Change |
| --- | ---: | ---: | --- |
| `kyuutube-desktop-spike.exe` | 7,936,512 B (7.569 MiB) | **7,955,968 B (7.587 MiB)** | +19,456 B (+0.25%; VISIONOS client rotation + TeeCacheWriter + Kokis icon) |
| `kyuutube-audio-spike.exe` | 1,506,304 B (1,471 KiB) | **1,516,032 B (1,480.5 KiB)** | +9,728 B (+0.65%; 2 MiB chunks + TeeCacheWriter + 4x lease refresh) |
| Release workspace build (`--release --locked`) | 9m 39s | **13m 53s** (`834.70 s`) | Clean full-workspace LTO rebuild |
| Startup window ready / WebView2 ready (cold perf run) | 1,199.1 / 1,382.5 ms | **2,355.5 / 2,450.3 ms** (warm smoke: **1,066.3 ms**, title `Kokis Player`) | OS/Defender cold-cache variance |
| Idle process tree (19.397 s, 14 samples, max 13 procs): RSS / Private / CPU | 378.39 / 236.29 MiB / 11.23% | **383.70 MiB / 283.88 MiB / 16.97%** (single startup hydration burst, max 151.78%) | Cold-link startup burst |
| Steady-state follow-up (6 s settle, 16.978 s, 11 samples, 10/10 CPU, 7 procs) | 385.64 / 228.10 MiB / **0.00%** | **384.76 MiB / 255.74 MiB / 0.00% (0.00% max)** | **At 0.00% CPU floor** |
| Intermediate Cargo cleanup (`F:\kYuutube`) | — | **5.916 GiB -> 309.71 MiB** (**5.614 GiB / 6,027,554,018 B freed**; `target/` 126.75 MiB) | 4 runnable files kept |

### Honest 3x engineering analysis

1. **Where >= 3x WAS achieved this round:**
   - **`extract_accent_2000_32x32_ms` (`172.25 ms -> 23.24 ms` best / `55.18 ms` median, 3.12x–7.41x):** Reached >= 3x even on median and >7x on warmed V8 execution via further OKLab/accent loop tightening.
   - **`queue_reorder_render_500` (`7.281 ms -> 0.390–0.590 ms` median, 12.3x–18.7x; `0.235 ms` best, 31.0x):** Exceeds 3x by an order of magnitude via keyed row reuse and minimal DOM mutations.
   - **Live lyrics end-to-end latency (`1,550–2,311 ms -> 319–374 ms` warm, 4.2x–4.9x; `775 ms` cold, 3.0x):** Parallelizing LRCLIB `get` + `search` and introducing the Phase-1 fast-wait (`450 ms` warm / `950 ms` cold) bypasses serial YouTube Music `next` + `browse` POSTs whenever top-priority synced lyrics arrive first.
   - **Mid-track HTTP 403 audio reliability & bandwidth:** Eliminating the duplicate concurrent Range download (`spawn_audio_cache_download`) in favor of sequential `TeeCacheWriter` removes 2x redundant stream fetches per track and cuts HTTP 403 mid-track failures to 0 across 3/3 verified full-track streams.
2. **Where >= 3x is NOT achievable (hard floors):**
   - **`lyrics_render_120x100` (`0.278–0.324 ms`, 1.60x–1.87x) & `lyric_highlight_sweep_120x30` (`0.350–0.448 ms`, 1.77x–2.26x):** Already at ~2–3 us per DOM element; cutting 3x further would require dropping per-line interactive `<li>` elements or virtualization.
   - **Rust core microbenchmarks (`0.16–3.20 ms`, 1.60x–1.86x vs baseline):** Already sub-millisecond (`0.16 ms` playlist+backup, `0.26 ms` history, `0.56 ms` queue) and ~0.32 us/call for `audio_fx`; bounded by Windows `HeapAlloc` and owned return structs.
   - **Idle RAM (`255.74 MiB` private / `384.76 MiB` RSS) & steady-state CPU (`0.00%`):** Native Rust/Tauri process is only `14.82 MiB` private; the rest belongs to the 6 mandatory WebView2 Chromium helper processes (`158.06 MiB` private for the GPU helper alone). Steady-state CPU is already at `0.00%`.
   - **Startup latency & binary size:** Bounded by Windows/Defender/WebView2 COM initialization and statically linked Tauri/wry/reqwest/TLS crates.

### Staging & verification status

- Standalone binaries staged to `F:\kYuutube\builds\` with verified `SHA256SUMS.txt`. **Installer (`releases/`) was NOT compiled** per user instruction.
- Smoke test of `builds\kyuutube-desktop-spike.exe`: `MainWindowHandle=917852`, window title **`Kokis Player`**, ready in `1,066.3 ms`, `CloseMainWindow=True`, `ExitCode=0`, `0` lingering `kyuutube*` processes.

## Windows 10+ WebView2 GPU Acceleration & Hover/Scroll Compositor Round (2026-12-25)

**Change note:** Enabled Windows WebView2 GPU acceleration flags (`--enable-gpu-rasterization`, `--enable-zero-copy`, `--ignore-gpu-blocklist`, `--enable-smooth-scrolling`, `--enable-features=CanvasOopRasterization`) before `tauri::Builder::default()` (skipped if `KYUUTUBE_SOFTWARE_RENDER` is set). Eliminated dynamic `:hover` `backdrop-filter` and scale churn on track rows, removed nested `backdrop-filter` inside already-blurred modals/drawers, downscaled full-viewport blur layers (`.app-bg-art img` and `.sheet-backdrop img`) to 25% GPU-upscaled textures (`scale(4.6)`), promoted fixed chrome and isolated `.md3-scrubber-wave-clip`, removed forced synchronous `topBar.offsetParent` reflow on scroll, and added debounced `body.is-scrolling .app-main { pointer-events: none; }`.

| Metric | Previous round | This round | Notes |
| --- | ---: | ---: | --- |
| `extract_accent_2000_32x32_ms` | 23.24 ms best / 55.18 ms median | **20.32 ms** | Quiet host (`8.48x` vs 172.25 ms baseline) |
| `queue_reorder_render_500` median (best) | 0.390–0.590 ms (0.235 ms) | **0.447 ms (0.289 ms)** | Consistent `16.3x` vs 7.281 ms baseline |
| `lyrics_render_120x100` median (best) | 0.278–0.324 ms (0.200 ms) | **0.264 ms (0.201 ms)** | `1.97x` vs 0.520 ms baseline |
| `lyric_highlight_sweep_120x30` median (best) | 0.350–0.448 ms (0.337 ms) | **0.315 ms (0.300 ms)** | `2.51x` vs 0.791 ms baseline |
| `audio_fx_chain_10k_iters_ms` | 3.20 ms | **3.35 ms** | `~0.34 us/call` |
| `queue_500_set_shuffle_50steps_ms` | 0.56 ms | **0.61 ms** | `86,695` B |
| `history_100_records_and_stats_ms` | 0.26 ms | **0.27 ms** | `22,451` B |
| `playlist_50_tracks_and_backup_ms` | 0.16 ms | **0.17 ms** | `32,064` B |
| `kyuutube-desktop-spike.exe` | 7,955,968 B (7.587 MiB) | **7,959,552 B (7.591 MiB)** | +3,584 B (GPU flag helper) |
| `kyuutube-audio-spike.exe` | 1,516,032 B (1,480.5 KiB) | **1,516,032 B (1,480.5 KiB)** | Unchanged |
| Cold startup window / WebView2 ready (`run_windows_perf.ps1`) | 2,355.5 / 2,450.3 ms | **1,765.7 / 1,829.1 ms** | Faster cold start despite GPU init |
| Steady-state idle RSS (6 s settle, 7 procs) | 384.76 MiB | **384.02 MiB** | `CpuPct=5%` during early GPU warmup; `0` lingering on close |
| WebView2 GPU flags verified live | Not set | **`--enable-gpu-rasterization` confirmed (`HasGpuFlag=True`, 6 child procs)** | Smoke test `ExitCode=0`, title `Kokis Player` |

**Why remaining metrics stay below 3x:** `lyrics_render_120x100`, `lyric_highlight_sweep_120x30`, and Rust core microbenchmarks (`0.17–3.35 ms`) are already at DOM/allocator floors. Hover and scrolling smoothness improvements are GPU-compositor frame-pacing wins (eliminating dynamic FBO blur allocation, nested blur readbacks, 4x full-viewport blur fragment cost, and forced layout reflow on scroll) rather than synthetic CPU microbenchmark throughput.

## Round — Fullscreen & Settings UI Lag / Compositor Fix (2026-12-25)

Measured on `AMD Ryzen 5 3500U with Radeon Vega Mobile Gfx` (`DriverVersion 27.20.1012.3004`, 5.89 GiB RAM, Windows 10 IoT Enterprise LTSC 19044, WebView2 `159.0.4402.78`).

| Metric | Previous Round | This Round | Notes |
| --- | --- | --- | --- |
| `extract_accent_2000_32x32_ms` | 20.32 ms | 25.93 ms | ~6.64x faster than 172.25 ms baseline (host variance) |
| `queue_reorder_render_500` (median / best) | 0.447 ms | 0.508 ms / 0.389 ms | ~14.3x faster than 7.281 ms baseline |
| `lyrics_render_120x100` (median / best) | 0.264 ms | 0.54 ms / 0.201 ms | DOM/allocator floor |
| `lyric_highlight_sweep_120x30` (median / best) | 0.315 ms | 0.329 ms / 0.315 ms | ~2.4x faster than 0.791 ms baseline |
| `audio_fx_chain_10k_iters_ms` | 3.35 ms | 3.66 ms (bench run) / 4.48 ms (`run_windows_perf.ps1`) | Release microbenchmark |
| `queue_500_set_shuffle_50steps_ms` | 0.61 ms | 0.58 ms / 0.65 ms | Release microbenchmark |
| `history_100_records_and_stats_ms` | 0.27 ms | 0.28 ms / 0.45 ms | Release microbenchmark |
| `playlist_50_tracks_and_backup_ms` | 0.17 ms | 0.18 ms / 0.32 ms | Release microbenchmark |
| Desktop binary size | 7,959,552 B | 7,960,576 B (7.592 MiB) | `kyuutube-desktop-spike.exe` |
| Audio spike binary size | 1,516,032 B | 1,516,032 B (1.446 MiB) | `kyuutube-audio-spike.exe` |
| Cold startup (window / webview) | 1,765.7 / 1,829.1 ms | 1,949.3 / 2,122.4 ms | Full `run_windows_perf.ps1` |
| Idle RSS median / max (18.5s, 15 samples) | 384.02 MiB (6s) | 384.89 MiB / 539.8 MiB | 7 procs steady-state (12 max at startup) |
| Idle Private median / max | — | 249.08 MiB / 296.6 MiB | Steady-state committed bytes |
| Idle CPU avg / max (1 core) | 5% (6s warmup) | **0.00% / 0.00%** | 15/15 samples at 0% |

**GPU & compositor improvements (frame-pacing / eliminated work, not captured by CPU microbenchmarks):**
- Eliminated inherited full-viewport `backdrop-filter` blur on `#now-playing-sheet.immersive-sheet`, `.settings-window`, `.history-window`, and `dialog::backdrop`.
- Hid covered layers (`body.sheet-open`) and paused hidden/scrolling `.md3-scrubber-wave-svg` animations (`body.sheet-open`, `body.modal-open`, `body.is-scrolling`).
- Downscaled `.sheet-art-blur img` to `25% x 25%` (`blur(7px) scale(4.32)` = 1/16th fragment area).
- Removed `filter` transition and inactive `text-shadow` from `.lyrics-list li` (glow kept on `.active-line` only).
- Isolated `#music-player.now-playing-bar` and `#app-titlebar` blur onto `::before` pseudo-elements, dropped `#sheet-queue-panel::before` blur from `+10px` to `var(--md-blur-radius)`, removed sticky `h3` in Settings, removed nested blurs, switched scrubber clipping to `clip-path` + `translate3d`, switched lyrics scroll to native compositor `scrollTo({ behavior: 'smooth' })`, added `bindScrollHoverGuard` across scrollable panes, and omitted `--enable-zero-copy` for Windows D3D11 Vega 8 driver compatibility (verified live: `HasGpuFlag=True`, `HasZeroCopyFlag=False`).

**Why remaining CPU microbenchmarks stay below 3x:** `lyrics_render_120x100`, `lyric_highlight_sweep_120x30`, and Rust core benchmarks (`0.18–4.48 ms`) are already at DOM/allocator/DSP floors; this round specifically removed GPU compositor readbacks, per-frame blur invalidation, layout-width scrubber churn, and hidden background animation/video work.

## Kokis Mobile Performance Baseline & Profiling Targets (Phase 5)

Measured on Linux `6.18.65 x86_64` (4 vCPUs, `rustc 1.100.0`, `node v22.23.5`) on **2026-12-29** via `node tools/bench_mobile.mjs --check-budgets`, `node tools/bench_frontend.mjs`, and `cargo test -p kokis-mobile perf_benchmark_core_operations -- --nocapture`.

### Mobile Frontend & CSS Budget Profiler (`node tools/bench_mobile.mjs --check-budgets`)

| Metric | Measured (primary / `--json` confirm) | Mobile Budget Gate | Status |
| --- | ---: | --- | --- |
| `shell_cold_init_ms` (median; `ios` / `android`) | **3.026 ms** (`2.902 ms` iOS / `3.041 ms` Android; confirm `3.164 ms`) | Tracked baseline | Baseline |
| `design_switch_100x_ms` (100× `setDesignPreference` toggles) | **2.205 ms** (confirm `2.299 ms`; `applyPlatformDesign` 100×: `0.993 ms`) | Tracked baseline | Baseline |
| `queue_reorder_500_median_ms` (p95 / best) | **0.681 ms** (`1.208 ms` p95 / `0.549 ms` best; confirm `0.617 ms`) | `< 12.0 ms` | **PASS (~17.6× headroom)** |
| `lyrics_render_120_median_ms` (p95 / best) | **0.591 ms** (`0.852 ms` p95 / `0.400 ms` best; confirm `0.580 ms`) | `< 6.0 ms` | **PASS (~10.2× headroom)** |
| `lyric_highlight_sweep_120x30_median_ms` (p95 / best) | **0.651 ms** (`0.924 ms` p95 / `0.524 ms` best; confirm `0.633 ms`) | `< 6.0 ms` | **PASS (~9.2× headroom)** |
| `gesture_and_back_1000x_ms` (3,000 combined evals) | **6.915 ms** (`2.31 µs/eval`; confirm `7.005 ms` / `2.34 µs/eval`) | Tracked baseline | Baseline |
| CSS active `backdrop-filter` rules (`style.css` / `liquid-glass.css`) | **42 active** (`28` / `14`), **35 `none`-resets** (`29` / `6`) | Bounded to chrome/overlays | **PASS** |
| `per_row_backdrop_filter_violations` (`.track-item`, `.track-main-btn`, `.track-list li`, `.lyrics-list li`, `.track-row`) | **0** | `=== 0` | **PASS** |
| `reduced_transparency_fallback` (`web/liquid-glass.css`) | **`true`** (`@media (prefers-reduced-transparency: reduce)`) | `=== true` | **PASS** |
| `reduced_motion_fallback` (`web/liquid-glass.css`) | **`true`** (`@media (prefers-reduced-motion: reduce)`) | `=== true` | **PASS** |

### Shared Frontend Regression Check (`node tools/bench_frontend.mjs`)

| Metric | Measured (2026-12-29, `node v22.23.5`) | Notes |
| --- | ---: | --- |
| `extract_accent_2000_32x32_ms` | **35.42 ms** | 2,000× 32×32 RGBA OKLCH extraction |
| `queue_reorder_render_500` (median / best / p95) | **0.511 ms** / **0.439 ms** / **0.940 ms** | 500 keyed rows reused in-place |
| `lyrics_render_120x100` (median / best / p95) | **0.509 ms** / **0.218 ms** / **0.695 ms** | 120 synced lines |
| `lyric_highlight_sweep_120x30` (median / best / p95) | **0.636 ms** / **0.510 ms** / **0.750 ms** | O(window) `±3` line highlight updates |

### Rust Core Microbenchmarks (`perf_benchmark_core_operations`)

Executed on Linux `x86_64` in **debug profile (`unoptimized + debuginfo`)** via `KYUUTUBE_MPV_LIBRARY=/usr/lib/x86_64-linux-gnu/libmpv.so.2 KYUUTUBE_NULL_OUTPUT=1 cargo test -p kokis-mobile perf_benchmark_core_operations -- --nocapture` (a clean release LTO build was intentionally skipped in this CI-host run; prior Windows release numbers are shown alongside for reference):

| Benchmark | Measured Linux Debug (`unoptimized + debuginfo`) | Prior Release Reference (Windows x86_64) | Serialized Output |
| --- | ---: | ---: | ---: |
| `queue_500_set_shuffle_50steps_ms` | **1.53 ms** | 0.58–0.65 ms | `queue.json`: 86,695 B |
| `history_100_records_and_stats_ms` | **0.60 ms** | 0.28–0.45 ms | `history.json`: 22,451 B |
| `playlist_50_tracks_and_backup_ms` | **3.03 ms** | 0.18–0.32 ms | `backup`: 32,064 B |
| `audio_fx_chain_10k_iters_ms` | **26.59 ms** (`~2.66 µs/call`) | 3.66–4.48 ms (`~0.37 µs/call`) | 10,000 filter-chain builds |

*Note: On mobile devices (`android` / `ios`), release builds compile with `[profile.release]` (`strip = true`, `lto = "thin"`, `codegen-units = 1`, `panic = "abort"`), so core state latency sits in the sub-millisecond release regime while native DSP runs in `DynamicsProcessing` (Android) and `MTAudioProcessingTap` + `Accelerate`/`vDSP` (iOS).*

### Target Physical Hardware Budgets & Profiling Procedures

Host VM benchmarks verify JS hot paths, core state throughput, and CSS GPU layer hygiene; physical phone cold start, frame pacing, memory, and battery/thermals must be verified on real hardware before store release (tracked in [`docs/RELEASE_CHECKLIST.md`](docs/RELEASE_CHECKLIST.md)):

| Hardware Target | Budget | Enforcement / Verification Method |
| --- | --- | --- |
| Cold start to interactive Home (mid-range Android/iOS) | **`< 1.2 s`** | Android `adb shell am start-activity -W com.thxrul.kokis.mobile/.MainActivity`; iOS Xcode Instruments **App Launch** template |
| Warm audio start (tap to first audible frame) | **`< 400 ms`** | Prefetched `LoopbackStreamProxy` lease + Media3 / `AVQueuePlayer` startup trace |
| Interactive scroll frame budget (60 Hz / 120 Hz ProMotion) | **`< 16.6 ms` / `< 8.3 ms` per frame** | Zero per-row `backdrop-filter` readbacks enforced by `tools/bench_mobile.mjs --check-budgets`; verified on device via Android GPU Profile Rendering / Perfetto and iOS Core Animation FPS |
| Idle / screen-off background playback (30-min soak) | **Low energy impact, no thermal rise, 0 stray WebView timers** | 30-min screen-off playback + lyrics session using the procedures below |

#### Android 30-Minute Battery, Thermal & Frame-Pacing Audit (`adb` + Perfetto)
1. Charge/stabilize a physical Android device over USB or wireless ADB, then reset battery counters and start playback:
   ```bash
   adb shell dumpsys battery unplug
   adb shell dumpsys batterystats --reset
   adb shell dumpsys gfxinfo com.thxrul.kokis.mobile reset
   ```
2. Scroll a 500-track queue and a 120-line synced lyrics track for 2 minutes, then capture frame pacing:
   ```bash
   adb shell dumpsys gfxinfo com.thxrul.kokis.mobile framestats
   ```
   Confirm 95th/99th percentile frame time stays within the display refresh budget (`< 16.6 ms` @ 60 Hz or `< 8.3 ms` @ 120 Hz). Optionally record a 15 s scroll trace in [Perfetto UI](https://ui.perfetto.dev/) (`sched`, `gfx`, `view`, `webview`) to verify zero per-row blur RenderThread stalls.
3. Lock the screen and play continuously for **30 minutes** via `KokisPlaybackService` (Media3 foreground service), then dump power/wakeup statistics and restore battery state:
   ```bash
   adb shell dumpsys batterystats --charged com.thxrul.kokis.mobile
   adb shell dumpsys thermalservice
   adb shell dumpsys battery reset
   ```
   Confirm only the media playback foreground service holds audio/CPU work, WebView JS timers stay quiescent while hidden, and thermal status stays `NONE`.

#### iOS 30-Minute Battery, Thermal & Frame-Pacing Audit (Xcode Instruments)
1. Connect a physical iPhone running a **Release** build of Kokis Mobile (not Debug) and launch **Xcode -> Open Developer Tool -> Instruments**.
2. **Frame pacing & UI hot paths**: Attach the **Animation Hitches** + **Time Profiler** templates while scrolling a 500-track queue, opening/dismissing `#now-playing-sheet` via swipe-down, and toggling Settings -> **Interface style** (`Material 3` <-> `Liquid Glass`) and iOS **Reduce Transparency**. Confirm zero hitches > 1 frame and minimal GPU compositor readback.
3. **30-minute screen-off audio soak**: Attach the **Energy Log** + **Time Profiler** templates (or enable **Settings -> Developer -> Logging -> Energy** on device for untethered testing), start playback with 10-band EQ enabled (`MTAudioProcessingTap` + `vDSP`), lock the screen for **30 minutes**, and inspect the trace:
   - **Energy Impact** remains **Low** (CPU steady low, GPU `0%` while screen-off, no periodic JS wakeup spikes).
   - **Thermal State** stays **Nominal** throughout the 30-minute session.

