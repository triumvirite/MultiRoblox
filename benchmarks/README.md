# MultiRoblox desktop prototype

This experiment compares the existing WPF account and instance views with two smaller native-control UIs. See [the measurements and recommendation](RESULTS.md) and [individual samples](results.csv).

## Try the Rust prototype

Build once, then open `rust/target/release/multiroblox-prototype.exe`. The preview runs offline with 500 generated accounts in 20 teams and 10 simulated sessions. Try searching for `Player04`, selecting Team 02 and starting one of the five matching accounts. Double-click an account to start it or an instance to stop it. All changes disappear on exit. The prototype has no login, account file access, network calls or Roblox process controls.

## Reproduce

Use Windows x64, PowerShell 7, Git, Rust with a Windows linker and the .NET 8 SDK. From the repository root run

```powershell
pwsh -NoProfile -File benchmarks/build.ps1
pwsh -NoProfile -File benchmarks/run.ps1 -Rounds 6
```

The build script also recognizes a local Rust installation under `artifacts/rust-tools`. When the required NuGet packages are already cached, pass `-PackageSource "$HOME\.nuget\packages"` to build offline for .NET. Rust dependencies are locked. Cargo's release output stays in the Rust project's target directory.

The script stages the current working copies of Git-tracked app sources in `artifacts/ui-bench/stage`. It substitutes a benchmark startup file, seeds the account store in memory, redirects app data to the run directory, and disables automatic update checks and the Roblox singleton service. It leaves the production project and Desktop installation alone. The staging changes depend on specific source lines and fail if those hooks change.

The runner launches one offscreen window at a time. Each run gets its own directory for timing markers and any WPF settings. A fresh CSV is saved under `artifacts/ui-bench/samples-*`. Keep other activity low during measurements. Rebuild after source changes. The Forms and WPF benchmark executables are only intended for the runner.
