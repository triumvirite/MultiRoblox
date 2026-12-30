# MultiRoblox for Windows, Rust build

The native build ships alongside the C# app on [Releases](https://github.com/triumvirite/MultiRoblox/releases). The [measurement notes](../../benchmarks/NATIVE.md) describe what was tested.

## Run

Download **MultiRoblox-Rust.exe** from the latest release. If building locally, extract the full `target/MultiRoblox-Rust-win-x64.zip` into a folder. Keep `WebView2Loader.dll` beside `multiroblox.exe` for GNU builds. Use the Windows x64 WebView2 runtime.

- Double-click the executable to use the existing MultiRoblox profile. Quit the C# version first, including its tray icon. Both builds use the same single-instance lock.
- For an offline preview, run `.\MultiRoblox-Rust.exe --demo` from the download folder. It starts with 500 fictional accounts and ten simulated sessions. Demo changes are temporary.
- Choose **Add account** to sign in through Roblox in a fresh WebView2 profile. The account list uses a checkmark for a validated session, an exclamation mark for re-login, and a triangle for a running session. **Edit** changes the alias, description and comma-separated categories. Ctrl or Shift selects multiple accounts.
- Enter a place ID or game link and optionally a Job ID. Choose **Join**, or save a double-click target with **Set quick join**. The game selector switches between favorites, recents, public servers and player finder. Servers with available slots are ordered from smallest to largest. Double-click a joinable result to launch it.
- **Leave** closes the selected client tree. **Close all** cancels queued launches and closes tracked jobs. **Quit** exits the app. **Settings** controls the tray, launch behavior, client path, refresh interval and FPS.
- **Tools** opens account actions, re-login, backups, import, data folder, Rust updates and local API settings. **Browser** opens a separate profile for the selected account.
- **Account grid** shows username, alias, description and categories. Double-click a cell to edit, press Enter to commit or Escape to discard, or use F2 for the entire row. Separate categories with commas. Click a heading to sort, drag to reorder or resize, then **Save** to apply changes. **Cancel** discards the batch.
- **Theme** lists Dark, Light and JSON files from the themes folder. Select **Open themes folder** to add a file such as `Ocean.json` containing `{"BgColor":"#101923","AccentColor":"#026b92"}`. The color keys match the C# app. Use hex RGB or ARGB values. Missing colors inherit Dark and alpha is ignored.
- **Player finder → History** reuses or clears recent queries. The most recent games tab is remembered across launches.

## Backups and migration

**Tools → Save encrypted account backup** writes a Windows-protected account file. Keep it private. **Restore missing accounts from backup** merges accounts on the same PC under the same Windows user. Existing IDs and user IDs are skipped. Settings and browser profiles are separate from the backup.

**Tools → Import account details from RAM JSON** reads a plain JSON array with Username, UserID, Alias, Description and Group. Rows need a username and positive user ID. Only metadata is imported. Double-click each imported row to sign in with Roblox. Encrypted third-party files, raw cookie paste, cookie export and ticket export are unsupported.

**Tools → Check for Rust updates** checks the latest GitHub release. After confirmation the app downloads only the Rust executable, checks its size and SHA-256 digest against GitHub metadata, saves the prior executable beside it and restarts. Finish account actions and close managed clients first.

## Data and compatibility

Normal mode shares `%APPDATA%\MultiRoblox\accounts.dat` and `settings.json`. It uses Windows user DPAPI version 1 and keeps unknown JSON fields. The first account write with an existing file makes an encrypted `accounts.before-rust.dat` backup. This backup may retain removed accounts. Unsupported encrypted formats and unreadable files stop startup. Browser-based login, account actions and real game launches require live verification. Job tracking only covers clients assigned to jobs owned by this process. An externally running client can still interfere with multiple launches.

The optional loopback API accepts a `Key` request header. It supports GET /GetAccounts, GET /GetInstances, POST /LaunchAccount, GET /GetLaunchAccount and POST /TerminateAccount. Launch requests return a queued acknowledgement.

## Build and test

Use PowerShell 7, Rust x64 and the WebView2 runtime. MSVC builds use the Windows SDK resource compiler to embed the app icon. GNU builds ship the WebView2 loader separately. From the repository root run

```powershell
pwsh -NoProfile -File src/MultiRoblox.Rust/build.ps1 -Test
```

Add `-Offline` with cached dependencies. The script recognizes a checkout-local toolchain under `artifacts/rust-tools`. Tests use disposable data, a blank WebView2 profile, loopback HTTP and ten fixture processes. They neither open the installed account store nor launch Roblox. Run the published build comparison with `benchmarks/run.ps1 -Native` after following the [benchmark build instructions](../../benchmarks/README.md).
