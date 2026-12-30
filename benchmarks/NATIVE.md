# Rust application benchmark

With the editable grid, theme reader, backup tools and updater built in, the [2.1.5 GNU release build](native-2.1.5.csv) reached ready in 34.0 ms, used 13.45 MiB working set and 2.58 MiB private bytes and completed a filter and status cycle in 2.16 ms. These are medians from three measured launches after one warmup, using the same offline workload. GitHub builds use MSVC and statically link the WebView2 loader. Their measurements can differ.

## Earlier comparison

The [expanded Rust app](../src/MultiRoblox.Rust/README.md) includes storage, WinHTTP, WebView2 integration, client tracking and the control API. It runs native Windows controls and draws the visible account rows on demand.

| Metric | C# WPF | Expanded Rust | Earlier Rust ZIP build |
|---|---:|---:|---:|
| Launch to ready | 800.0 ms | 36.5 ms | 53.5 ms |
| Idle working set | 249.73 MiB | 17.37 MiB | 17.37 MiB |
| Private bytes | 159.79 MiB | 2.95 MiB | 2.97 MiB |
| Filter and status cycle | 121.10 ms | 3.36 ms | 4.49 ms |
| Idle CPU time sampled | 0 ms | 0 ms | 0 ms |

The first two columns come from the same [alternating run](native-comparison.csv). In that file, Native is the expanded app and Rust is the earlier preview. The [final run](native-final.csv) repeated the same workload on the packaged Rust binary alone after pending-launch cancellation and tab handling fixes. Both runs excluded one warmup and used six measured launches per app. That ZIP is 609,236 bytes and contains the 1,025,024-byte executable and 165,968-byte WebView2 loader.

The [workload](RESULTS.md) uses 500 generated accounts and 10 simulated client rows. The native window is 1100 × 750 and the WPF window is 1000 × 640. No live sign-in, background validation, embedded browser, real client monitoring, disk account loading or gameplay is included in the timing. UI timings varied between runs, particularly for the original preview. Compare builds within a run when possible. The idle CPU counter did not resolve a difference.

Run `pwsh -File benchmarks/run.ps1 -Native` for the three-way comparison or `pwsh -File benchmarks/run.ps1 -NativeOnly` for just the application. Build the [benchmark projects](README.md) and [Rust app](../src/MultiRoblox.Rust/README.md) first.
