# Run with PowerShell 7 on Windows x64, .NET 8 and Rust.
param([string]$PackageSource)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$build = Join-Path $root 'artifacts\ui-bench'
$stage = Join-Path $build 'stage'
$manifest = Join-Path $PSScriptRoot 'rust\Cargo.toml'

# Also support a checkout-local GNU Rust toolchain without a system MinGW installation.
$tools = Join-Path $root 'artifacts\rust-tools'
if (Test-Path "$tools\cargo\bin\cargo.exe") {
    $env:RUSTUP_HOME = "$tools\rustup"
    $env:CARGO_HOME = "$tools\cargo"
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
$selfContained = Join-Path (rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained'
if (Test-Path "$selfContained\x86_64-w64-mingw32-gcc.exe") {
    $env:PATH = "$selfContained;$env:PATH"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "$selfContained\x86_64-w64-mingw32-gcc.exe"
}
cargo test --locked --manifest-path $manifest
if ($LASTEXITCODE) { throw 'Rust tests failed' }
cargo build --release --locked --manifest-path $manifest
if ($LASTEXITCODE) { throw 'Rust build failed' }

# Copy only tracked app sources. All harness changes are confined to the ignored staging directory.
$files = git -C $root ls-files src
if ($LASTEXITCODE -or !$files) { throw 'Expected a MultiRoblox checkout' }
foreach ($file in $files) {
    $dest = Join-Path $stage $file
    [void][IO.Directory]::CreateDirectory((Split-Path $dest))
    Copy-Item -LiteralPath "$root\$file" -Destination $dest -Force
}

function Edit-StagedSource($file, $before, $after) {
    $source = [IO.File]::ReadAllText($file)
    if (!$source.Contains($before)) { throw "Source changed, review benchmark hook in $file" }
    [IO.File]::WriteAllText($file, $source.Replace($before, $after))
}

$app = "$stage\src\MultiRoblox.App"
$core = "$stage\src\MultiRoblox.Core"
Copy-Item "$PSScriptRoot\Bench.cs" "$app\Bench.cs" -Force
Copy-Item "$PSScriptRoot\WpfStartup.cs" "$app\App.xaml.cs" -Force
Edit-StagedSource "$core\AppPaths.cs" 'Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData)' 'Environment.CurrentDirectory'
Edit-StagedSource "$app\AppServices.cs" '        ApplyMultiInstance();' ''
Edit-StagedSource "$app\ViewModels\MainViewModel.cs" '        _ = CheckForUpdateSilentlyAsync();' ''
Edit-StagedSource "$core\Storage\AccountStore.cs" '    public void Load()' @'
    public void SeedBenchmark(IEnumerable<Account> accounts) => _accounts.AddRange(accounts);
    public void Load()
'@

$restore = @()
if ($PackageSource) { $restore = @('--source', $PackageSource, '-p:NuGetAudit=false') }
dotnet publish "$app\MultiRoblox.App.csproj" -c Release -o "$build\wpf" @restore
if ($LASTEXITCODE) { throw 'WPF build failed' }
dotnet publish "$PSScriptRoot\forms\Control.csproj" -c Release -o "$build\forms" @restore
if ($LASTEXITCODE) { throw 'Forms build failed' }
