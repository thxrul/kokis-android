<#
.SYNOPSIS
    Runs real Windows performance measurements for kYuutube release binaries.
.DESCRIPTION
    Measures:
      1. Rust workspace release build timing (optional via -SkipBuild)
      2. Release binary sizes (kyuutube-desktop-spike.exe, kyuutube-audio-spike.exe)
      3. Real Tauri + WebView2 process-tree idle measurements (WorkingSet/RSS,
         Private Bytes, CPU % of one core, process count, cold startup timing)
         using tools\Measure-ProcessTree.ps1
      4. Core/storage/queue/history/audio-fx performance microbenchmarks in release mode
    Writes structured JSON output to reports\windows-perf.json.
#>
param(
    [string]$RepoRoot = (Split-Path -Parent $PSScriptRoot),
    [ValidateRange(15, 300)][int]$IdleSeconds = 18,
    [string]$OutputPath = '',
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'

# Ensure GNU self-contained binutils (e.g. dlltool.exe) are on PATH if present.
if (-not (Get-Command dlltool.exe -ErrorAction SilentlyContinue)) {
    try {
        $sysroot = (& rustc --print sysroot 2>$null).Trim()
        $gnuSelfContained = Join-Path $sysroot 'lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained'
        if ($sysroot -and (Test-Path -LiteralPath $gnuSelfContained)) {
            $env:PATH = "$gnuSelfContained;$env:PATH"
        }
    } catch {
    }
}

if ([string]::IsNullOrWhiteSpace($OutputPath)) {
    $OutputPath = Join-Path $RepoRoot 'reports\windows-perf.json'
}

$measureScript = Join-Path $RepoRoot 'tools\Measure-ProcessTree.ps1'
if (-not (Test-Path -LiteralPath $measureScript)) {
    throw "Missing measurement helper: $measureScript"
}

function Get-WebView2Version {
    $regPaths = @(
        'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
        'HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}',
        'HKCU:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
    )
    foreach ($path in $regPaths) {
        if (Test-Path -LiteralPath $path) {
            try {
                $pv = (Get-ItemProperty -LiteralPath $path -ErrorAction Stop).pv
                if ($pv) { return [string]$pv }
            } catch {
            }
        }
    }
    return 'not-detected'
}

function Get-DescendantPids([int]$RootPid) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
    $tree = [Collections.Generic.HashSet[int]]::new()
    [void]$tree.Add($RootPid)
    do {
        $added = $false
        foreach ($item in $all) {
            if ($tree.Contains([int]$item.ParentProcessId) -and $tree.Add([int]$item.ProcessId)) {
                $added = $true
            }
        }
    } while ($added)
    return ,@($all | Where-Object { $tree.Contains([int]$_.ProcessId) })
}

$os = Get-CimInstance Win32_OperatingSystem
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$cs = Get-CimInstance Win32_ComputerSystem
$rustcVer = (& rustc --version).Trim()
$cargoVer = (& cargo --version).Trim()
$webview2Ver = Get-WebView2Version

$environment = [ordered]@{
    timestamp_utc = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    os_caption = $os.Caption.Trim()
    os_version = $os.Version
    os_build = $os.BuildNumber
    cpu_name = $cpu.Name.Trim()
    cpu_cores = [int]$cpu.NumberOfCores
    cpu_logical_processors = [int]$cpu.NumberOfLogicalProcessors
    total_ram_gib = [Math]::Round($cs.TotalPhysicalMemory / 1GB, 2)
    rustc_version = $rustcVer
    cargo_version = $cargoVer
    webview2_runtime_version = $webview2Ver
}

$buildMetrics = [ordered]@{
    skipped = [bool]$SkipBuild
    release_build_seconds = $null
}

Push-Location -LiteralPath $RepoRoot
try {
    if (-not $SkipBuild) {
        Write-Host 'Building release workspace (cargo build --release --locked --workspace)...'
        $buildWatch = [Diagnostics.Stopwatch]::StartNew()
        $prevEap = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        & cargo build --release --locked --workspace
        $buildExit = $LASTEXITCODE
        $ErrorActionPreference = $prevEap
        $buildWatch.Stop()
        if ($buildExit -ne 0) {
            throw "Release build failed with exit code $buildExit"
        }
        $buildMetrics.release_build_seconds = [Math]::Round($buildWatch.Elapsed.TotalSeconds, 2)
    }

    $desktopExe = Join-Path $RepoRoot 'target\release\kyuutube-desktop-spike.exe'
    $audioExe = Join-Path $RepoRoot 'target\release\kyuutube-audio-spike.exe'
    if (-not (Test-Path -LiteralPath $desktopExe)) {
        throw "Desktop release binary not found: $desktopExe"
    }
    if (-not (Test-Path -LiteralPath $audioExe)) {
        throw "Audio release binary not found: $audioExe"
    }

    $desktopInfo = Get-Item -LiteralPath $desktopExe
    $audioInfo = Get-Item -LiteralPath $audioExe
    $binarySizes = [ordered]@{
        desktop_exe = [ordered]@{
            name = $desktopInfo.Name
            bytes = [int64]$desktopInfo.Length
            mib = [Math]::Round($desktopInfo.Length / 1MB, 3)
        }
        audio_exe = [ordered]@{
            name = $audioInfo.Name
            bytes = [int64]$audioInfo.Length
            kib = [Math]::Round($audioInfo.Length / 1KB, 2)
            mib = [Math]::Round($audioInfo.Length / 1MB, 3)
        }
    }

    Write-Host "Launching $($desktopInfo.Name) for cold startup + ${IdleSeconds}s process-tree idle measurement..."
    $tempTreeJson = Join-Path ([IO.Path]::GetTempPath()) ("kyuutube-tree-" + [Guid]::NewGuid().ToString('N') + '.json')
    $startupWatch = [Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $desktopExe -WorkingDirectory $RepoRoot -PassThru
    $windowReadyMs = $null
    $webviewReadyMs = $null
    $treeResult = $null

    try {
        # Measure cold startup time until main window handle & WebView2 helper process appear.
        $pollLimitMs = 15000
        while ($startupWatch.ElapsedMilliseconds -lt $pollLimitMs) {
            if ($proc.HasExited) {
                throw "Desktop process exited prematurely during startup (exit code $($proc.ExitCode))"
            }
            $proc.Refresh()
            if ($null -eq $windowReadyMs -and $proc.MainWindowHandle -ne [IntPtr]::Zero) {
                $windowReadyMs = [Math]::Round($startupWatch.Elapsed.TotalMilliseconds, 1)
            }
            if ($null -eq $webviewReadyMs) {
                $descendants = Get-DescendantPids -RootPid $proc.Id
                if ($descendants | Where-Object { $_.Name -like '*webview2*' }) {
                    $webviewReadyMs = [Math]::Round($startupWatch.Elapsed.TotalMilliseconds, 1)
                }
            }
            if ($null -ne $windowReadyMs -and $null -ne $webviewReadyMs) {
                break
            }
            Start-Sleep -Milliseconds 50
        }

        # Allow initial DOM/CSS paint to settle before collecting idle window samples.
        Start-Sleep -Seconds 2

        & $measureScript -RootProcessId $proc.Id -Seconds $IdleSeconds -OutputPath $tempTreeJson
        if ($LASTEXITCODE -ne 0) {
            throw "Measure-ProcessTree.ps1 failed with exit code $LASTEXITCODE"
        }
        $treeResult = Get-Content -LiteralPath $tempTreeJson -Raw | ConvertFrom-Json
    } finally {
        if ($proc -and -not $proc.HasExited) {
            try {
                [void]$proc.CloseMainWindow()
                [void]$proc.WaitForExit(5000)
            } catch {
            }
        }
        if ($proc) {
            try {
                $remaining = Get-DescendantPids -RootPid $proc.Id
                foreach ($p in $remaining) {
                    Stop-Process -Id ([int]$p.ProcessId) -Force -ErrorAction SilentlyContinue
                }
            } catch {
            }
            if (-not $proc.HasExited) {
                Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
            }
        }
        if (Test-Path -LiteralPath $tempTreeJson) {
            Remove-Item -LiteralPath $tempTreeJson -Force -ErrorAction SilentlyContinue
        }
    }

    $cpuSamples = @($treeResult.samples | Where-Object { $null -ne $_.one_core_cpu_percent } | ForEach-Object { [double]$_.one_core_cpu_percent })
    $maxCpu = if ($cpuSamples.Count -gt 0) { [Math]::Round(($cpuSamples | Measure-Object -Maximum).Maximum, 2) } else { 0.0 }

    # Pick representative sample closest to median RSS.
    $repSample = $treeResult.samples | Sort-Object { [Math]::Abs([double]$_.rss_sum_mib - [double]$treeResult.rss_median_mib) } | Select-Object -First 1

    $idleSummary = [ordered]@{
        status = $treeResult.status
        incomplete_sample_count = [int]$treeResult.incomplete_sample_count
        measurement = $treeResult.measurement
        sample_interval_seconds = 1.0
        duration_seconds = [double]$treeResult.duration_seconds
        sample_count = @($treeResult.samples).Count
        cold_startup_window_ready_ms = $windowReadyMs
        cold_startup_webview_ready_ms = $webviewReadyMs
        rss_median_mib = [double]$treeResult.rss_median_mib
        rss_max_mib = [double]$treeResult.rss_max_mib
        private_bytes_median_mib = [double]$treeResult.private_bytes_median_mib
        private_bytes_max_mib = [double]$treeResult.private_bytes_max_mib
        average_one_core_cpu_percent = [double]$treeResult.average_one_core_cpu_percent
        max_one_core_cpu_percent = $maxCpu
        max_process_count = [int]$treeResult.max_process_count
        representative_process_tree = @($repSample.processes)
    }

    Write-Host 'Running release-mode core & parser performance microbenchmarks...'
    $benchWatch = [Diagnostics.Stopwatch]::StartNew()
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $benchOutput = & cargo test --release --locked -p kyuutube-desktop-spike perf_benchmark -- --nocapture 2>&1
    $benchExit = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    $benchWatch.Stop()

    $microbenchmarks = $null
    if ($benchExit -eq 0) {
        $jsonLine = $benchOutput | ForEach-Object { [string]$_ } | Where-Object { $_ -match '^PERF_BENCH_JSON:' } | Select-Object -First 1
        if ($jsonLine) {
            $microbenchmarks = ($jsonLine -replace '^PERF_BENCH_JSON:', '') | ConvertFrom-Json
        }
    }

    $coreTestWatch = [Diagnostics.Stopwatch]::StartNew()
    $prevEap = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    & cargo test --release --locked -p kyuutube-core -p kyuutube-youtube-account --quiet
    $coreTestExit = $LASTEXITCODE
    $ErrorActionPreference = $prevEap
    $coreTestWatch.Stop()
    if ($coreTestExit -ne 0) {
        throw "Release-mode unit tests failed with exit code $coreTestExit"
    }

    $report = [ordered]@{
        schema_version = 1
        platform = 'windows-x86_64'
        environment = $environment
        build = $buildMetrics
        binary_sizes = $binarySizes
        desktop_idle = $idleSummary
        core_benchmarks = [ordered]@{
            bench_exit_code = $benchExit
            bench_wall_seconds = [Math]::Round($benchWatch.Elapsed.TotalSeconds, 3)
            release_unit_suite_seconds = [Math]::Round($coreTestWatch.Elapsed.TotalSeconds, 3)
            metrics = $microbenchmarks
        }
        caveats = @(
            'Idle measurement covers the compiled Windows Tauri desktop binary plus all WebView2 helper child processes.',
            'WorkingSet64 sum (RSS) can double-count shared pages across processes; PrivateMemorySize64 sum reports private committed bytes.',
            'No live YouTube Music network streaming, physical audio output, or 2-hour soak test is included in this runner.'
        )
    }

    $outDir = Split-Path -Parent $OutputPath
    if ($outDir -and -not (Test-Path -LiteralPath $outDir)) {
        New-Item -ItemType Directory -Path $outDir -Force | Out-Null
    }
    $report | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $OutputPath -Encoding utf8
    Write-Host "Saved Windows performance report to $OutputPath"
    Write-Host ("Summary: desktop={0} MiB, audio={1} KiB, startup(window={2}ms, webview={3}ms), RSS median={4} MiB, Private median={5} MiB, CPU avg={6}%, max procs={7}" -f `
        $binarySizes.desktop_exe.mib, $binarySizes.audio_exe.kib, $windowReadyMs, $webviewReadyMs, `
        $idleSummary.rss_median_mib, $idleSummary.private_bytes_median_mib, `
        $idleSummary.average_one_core_cpu_percent, $idleSummary.max_process_count)
} finally {
    Pop-Location
}
