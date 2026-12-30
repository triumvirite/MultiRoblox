# Windows x64, PowerShell 7. Build beside the desktop app without replacing it.
param([switch]$Test, [switch]$Offline)
$ErrorActionPreference = 'Stop'
$tools = Join-Path $PSScriptRoot '..\..\artifacts\rust-tools'
if (Test-Path "$tools\cargo\bin\cargo.exe") {
    $env:RUSTUP_HOME = (Resolve-Path "$tools\rustup").Path
    $env:CARGO_HOME = (Resolve-Path "$tools\cargo").Path
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
$selfContained = Join-Path (rustc --print sysroot) 'lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained'
if (Test-Path "$selfContained\x86_64-w64-mingw32-gcc.exe") {
    $env:PATH = "$selfContained;$env:PATH"
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "$selfContained\x86_64-w64-mingw32-gcc.exe"
}
Push-Location $PSScriptRoot
try {
    $options = @('--locked')
    if ($Offline) { $options += '--offline' }
    $msvc = (rustc -Vv | Out-String) -match 'host: x86_64-pc-windows-msvc'
    if ($msvc) {
        $rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe" |
            Sort-Object FullName -Descending | Select-Object -First 1
        if (!$rc) { throw 'Install the Windows SDK with the MSVC build tools.' }
        $resource = Join-Path $PSScriptRoot 'target\app.res'
        New-Item -ItemType Directory -Force target | Out-Null
        & $rc.FullName /nologo /fo $resource app.rc
        if ($LASTEXITCODE) { throw 'Compiling the icon failed' }
        cargo rustc --release @options -- -C "link-arg=$resource"
    } else {
        cargo build --release @options
    }
    if ($LASTEXITCODE) { throw 'Rust build failed' }
    $files = @('target\release\multiroblox.exe')
    if (!$msvc) {
        $loader = Get-ChildItem 'target/release/build/webview2-com-sys/*/out/x64/WebView2Loader.dll' |
            Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (!$loader) { throw 'WebView2 loader not found' }
        Copy-Item -LiteralPath $loader.FullName -Destination 'target\release\WebView2Loader.dll' -Force
        $files += 'target\release\WebView2Loader.dll'
        $env:PATH = "$PSScriptRoot\target\release;$env:PATH"
    }
    if ($Test) {
        cargo test @options -- --include-ignored
        if ($LASTEXITCODE) { throw 'Rust tests failed' }
    }
    Compress-Archive -LiteralPath $files -DestinationPath 'target\MultiRoblox-Rust-win-x64.zip' -Force
    Get-Item -LiteralPath $files | Select-Object FullName,Length
}
finally { Pop-Location }
