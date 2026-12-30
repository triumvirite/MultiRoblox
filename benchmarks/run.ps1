param(
    [ValidateRange(1, 50)][int]$Rounds = 6,
    [switch]$SkipWarmup,
    [switch]$Native,
    [switch]$NativeOnly
)

$ErrorActionPreference = 'Stop'
$build = Join-Path (Split-Path $PSScriptRoot) 'artifacts\ui-bench'
$programs = [ordered]@{
    WPF = "$build\wpf\MultiRoblox.exe"
    Rust = "$PSScriptRoot\rust\target\release\multiroblox-prototype.exe"
    Forms = "$build\forms\FormsControl.exe"
}
if ($Native -or $NativeOnly) {
    $programs = [ordered]@{
        WPF = $programs.WPF
        Native = Join-Path (Split-Path $PSScriptRoot) 'src\MultiRoblox.Rust\target\release\multiroblox.exe'
        Rust = $programs.Rust
    }
    if ($NativeOnly) { $programs = [ordered]@{ Native = $programs.Native } }
}
foreach ($exe in $programs.Values) {
    if (!(Test-Path -LiteralPath $exe)) { throw "Run build.ps1 first. Missing $exe" }
}
$names = @($programs.Keys)
$run = Join-Path $build ("samples-" + [guid]::NewGuid().ToString('N'))
$frequency = [Diagnostics.Stopwatch]::Frequency

function Get-MedianValue($values) {
    $sorted = @($values | Sort-Object)
    $half = [int][Math]::Floor($sorted.Count / 2)
    ($sorted[$half] + $sorted[$sorted.Count - 1 - $half]) / 2
}

function Measure-Client($name, $round) {
    $directory = Join-Path $run "$round-$name"
    [void][IO.Directory]::CreateDirectory($directory)
    $exe = $programs[$name]
    $proc = [Diagnostics.Process]::new()
    $proc.StartInfo = [Diagnostics.ProcessStartInfo]::new($exe, '--benchmark')
    $proc.StartInfo.WorkingDirectory = $directory
    $proc.StartInfo.UseShellExecute = $false
    $proc.StartInfo.CreateNoWindow = $true
    $ready = Join-Path $directory 'ready.txt'
    $work = Join-Path $directory 'work.txt'
    try {
        $start = [Diagnostics.Stopwatch]::GetTimestamp()
        if (!$proc.Start()) { throw "Could not launch $name" }
        while (![IO.File]::Exists($ready)) {
            if ($proc.HasExited -or [Diagnostics.Stopwatch]::GetElapsedTime($start).TotalSeconds -gt 30) {
                throw "$name did not report ready. Exit code $($proc.ExitCode)"
            }
            Start-Sleep -Milliseconds 15
        }
        # Account for file creation before the timestamp write finishes.
        Start-Sleep -Milliseconds 20
        $stamp = [long][IO.File]::ReadAllText($ready)
        if ($stamp -lt $start) { throw 'Invalid startup marker' }
        $private = @()
        $working = @()
        foreach ($second in 1..4) {
            $remaining = $second * 1000 - [Diagnostics.Stopwatch]::GetElapsedTime($stamp).TotalMilliseconds
            if ($remaining -gt 0) { Start-Sleep -Milliseconds ([int]$remaining) }
            $proc.Refresh()
            if ($proc.HasExited -or [Diagnostics.Stopwatch]::GetElapsedTime($stamp).TotalSeconds -gt 4.45) {
                throw "Invalid idle sample for $name"
            }
            $private += $proc.PrivateMemorySize64
            $working += $proc.WorkingSet64
            if ($second -eq 1) { $cpuStart = $proc.TotalProcessorTime }
        }
        $cpu = ($proc.TotalProcessorTime - $cpuStart).TotalMilliseconds
        if (!$proc.WaitForExit(30000) -or $proc.ExitCode -ne 0 -or !(Test-Path -LiteralPath $work)) {
            throw "Workload failed for $name"
        }
        [pscustomobject]@{
            Round = $round
            App = $name
            ExeBytes = (Get-Item -LiteralPath $exe).Length
            StartupMs = [math]::Round(($stamp - $start) * 1000 / $frequency, 3)
            PrivateMiB = [math]::Round((Get-MedianValue $private) / 1MB, 3)
            WorkingMiB = [math]::Round((Get-MedianValue $working) / 1MB, 3)
            IdleCpuMs = $cpu
            CycleMs = [double][IO.File]::ReadAllText($work) / 10000
        }
    }
    finally {
        if (!$proc.HasExited) { $proc.Kill() }
        $proc.Dispose()
    }
}

$first = if ($SkipWarmup) { 1 } else { 0 }
foreach ($round in $first..$Rounds) {
    # Rotate the starting app and alternate direction across blocks of three.
    $direction = if (($round % 6) -in 1,2,3) { 1 } else { -1 }
    foreach ($index in 0..($names.Count - 1)) {
        $name = $names[($round + $index * $direction + $names.Count) % $names.Count]
        $row = Measure-Client $name $round
        Write-Host "$round $name $($row.StartupMs) ms startup, $($row.PrivateMiB) MiB private, $($row.CycleMs) ms/cycle"
        if ($round -gt 0) { $row | Export-Csv -Path "$run\results.csv" -Append -NoTypeInformation }
    }
}
Write-Host "Raw results in $run\results.csv"
$samples = Import-Csv -LiteralPath "$run\results.csv"
Write-Host 'Medians across measured rounds'
foreach ($name in $names) {
    $rows = @($samples | Where-Object App -eq $name)
    $summary = [ordered]@{ App = $name; ExeMiB = [math]::Round($rows[0].ExeBytes / 1MB, 3) }
    foreach ($metric in 'StartupMs','PrivateMiB','WorkingMiB','IdleCpuMs','CycleMs') {
        $values = $rows | ForEach-Object { [double]$_.$metric }
        $summary[$metric] = [math]::Round((Get-MedianValue $values), 3)
    }
    [pscustomobject]$summary
}
