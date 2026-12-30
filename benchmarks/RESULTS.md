# Is a Rust rewrite worth it?

**Prototype the full workflow before committing to a rewrite.** On this PC the Rust preview met the targets for file size, idle memory and startup. The remaining question is whether it keeps those gains once it handles persistent accounts, WebView2 and real client lifecycles. The simpler C# control also handled the interaction workload quickly, so switching languages is optional if the main goal is faster filtering.

## Measured results

Medians from six measured launches per build after one excluded warmup each. See [all 18 observations](results.csv).

| Metric | Current C# WPF view | Reduced C# Forms | Rust Win32 preview |
|---|---:|---:|---:|
| Release executable | 79.86 MiB | 68.28 MiB | 270 KiB |
| Launch to UI ready | 839.5 ms | 227.7 ms | 23.2 ms |
| Launch range | 812–880 ms | 223–1,049 ms | 20–40 ms |
| Idle private bytes | 160.31 MiB | 42.28 MiB | 1.40 MiB |
| Idle working set | 246.37 MiB | 102.25 MiB | 9.18 MiB |
| One filter and status cycle | 99.26 ms | 5.08 ms | 3.44 ms |
| Cycle range | 96.59–102.32 ms | 4.04–8.84 ms | 3.01–5.81 ms |

The Rust preview used about 96% less resident memory and reached its ready marker about 97% sooner than the WPF benchmark build. The Forms control completed a cycle within 1.7 ms of Rust at the median, with overlapping ranges. The Rust preview's clearest advantages over both C# builds were memory, startup and distribution size. All three registered 0 ms of CPU time during the three-second idle intervals at the available counter resolution. This test cannot establish a meaningful idle CPU difference.

## What was measured

- **Machine and builds.** Intel Core i7-14700KF, Windows x64 build 26300, .NET SDK 8.0.424 and Rust 1.101.0 GNU. Release builds ran one at a time with all six launch orders represented. Both C# apps bundled the .NET runtime in compressed single files. Rust used the Windows system libraries.
- **Current app.** The WPF build uses the production main window, account and instance views, bindings and services from commit `6182f4d`. A separate startup harness supplies in-memory synthetic data and skips the tray, single-instance activation, updater, user file loading, API, keep-alive and Roblox integration. The installed executable was left untouched.
- **Smaller interfaces.** The Rust preview and WinForms control use two simple native lists, a search field and a category selector. They have less layout and data-binding work than the production interface. The Forms app is an experimental control, and the Rust app supports interactive simulated starts and stops. Neither implements production feature parity.
- **Startup and memory.** Each app creates an offscreen 1000 × 640 window populated with 500 accounts in 20 teams and 10 simulated instances. Startup runs from immediately before process launch to WPF ContentRendered, Forms Shown with refresh, or Win32 show with synchronous repaint. These are approximate UI readiness signals on a warm machine. Memory is the median of four samples taken one second apart after readiness. Working set includes shared pages resident in RAM. Private bytes measure committed private memory, including pages that may not be resident.
- **Interactions.** Each cycle searches for `Player04`, selects Team 02, clears the search and resets to all teams, checking for 100, 5, 25 and 500 rows respectively. It changes all ten simulated states to Launching and back to Running. Each process warms up once and times ten cycles. Times include UI updates and layout, with framework-specific ways to flush changes. They do not measure keyboard-to-display latency.
- **Limits.** This is a UI comparison on one machine. It excludes encrypted file I/O, live networking, embedded browser memory, real process monitoring, game launch times and Roblox FPS. The executable sizes include different feature sets. No result here predicts the exact footprint of a complete port.

## Decision

If responsiveness is the main issue, profile the WPF account list and instance grid first. The control shows that a small C# interface can already do this workload in roughly 5 ms. If small downloads and low resident memory matter most, the next useful Rust milestone is one end-to-end workflow with disposable test data, browser open and close, persistent storage, and monitoring ten controlled test processes. Repeat this comparison with those costs included. The original decision thresholds were a standalone executable below 15 MiB, at least 50% lower idle memory, at least 40% faster startup and equivalent functionality.

[Build and run instructions](README.md)
