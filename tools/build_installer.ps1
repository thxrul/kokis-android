<#
.SYNOPSIS
    Stages the final standalone build into builds\ and compiles the Windows
    installer executable into releases\.
#>
param(
    [string]$RepoRoot = (Split-Path -Parent $PSScriptRoot),
    [string]$ReleaseDir = '',
    [string]$Version = '0.0.1'
)

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($ReleaseDir)) {
    $ReleaseDir = Join-Path $RepoRoot 'target\release'
}

$buildsDir = Join-Path $RepoRoot 'builds'
$releasesDir = Join-Path $RepoRoot 'releases'
$installerSrc = Join-Path $RepoRoot 'tools\installer\kyuutube_installer.rs'

if (-not (Test-Path -LiteralPath $installerSrc)) {
    throw "Missing installer source: $installerSrc"
}

$required = @(
    'kyuutube-desktop-spike.exe',
    'kyuutube-audio-spike.exe',
    'libmpv-2.dll',
    'WebView2Loader.dll'
)
foreach ($name in $required) {
    $src = Join-Path $ReleaseDir $name
    if (-not (Test-Path -LiteralPath $src)) {
        throw "Missing required release artifact: $src"
    }
}

# 1. Stage standalone final build into builds\
New-Item -ItemType Directory -Path $buildsDir -Force | Out-Null
Get-ChildItem -LiteralPath $buildsDir -Force | Remove-Item -Recurse -Force
foreach ($name in $required) {
    Copy-Item -LiteralPath (Join-Path $ReleaseDir $name) -Destination (Join-Path $buildsDir $name) -Force
}

$buildSums = foreach ($name in $required) {
    $h = (Get-FileHash -LiteralPath (Join-Path $buildsDir $name) -Algorithm SHA256).Hash.ToLowerInvariant()
    "$h  $name"
}
$buildSums | Set-Content -LiteralPath (Join-Path $buildsDir 'SHA256SUMS.txt') -Encoding ascii

# 2. Pack builds\ payload into compressed tar.gz using Windows built-in tar.exe
$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ("kyuutube-inst-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null
try {
    $stubExe = Join-Path $tempRoot 'stub.exe'
    $payloadGz = Join-Path $tempRoot 'payload.tar.gz'

    $tarExe = 'C:\Windows\System32\tar.exe'
    if (-not (Test-Path -LiteralPath $tarExe)) { $tarExe = 'tar.exe' }
    Write-Host 'Compressing standalone build payload...'
    & $tarExe -czf $payloadGz -C $buildsDir @required
    if ($LASTEXITCODE -ne 0) {
        throw "tar.exe failed with exit code $LASTEXITCODE"
    }

    # 3. Compile pure-std Rust Windows installer stub (uses active RUSTFLAGS/PATH GNU shims if set)
    Write-Host 'Compiling native Windows installer stub...'
    $rustcArgs = @('--edition', '2021', '-O', '-C', 'strip=symbols', '-o', $stubExe, $installerSrc)
    if ($env:RUSTFLAGS) {
        $rustcArgs = @($env:RUSTFLAGS -split '\s+' | Where-Object { $_ -ne '' }) + $rustcArgs
    }
    & rustc @rustcArgs
    if ($LASTEXITCODE -ne 0) {
        throw "rustc installer stub build failed with exit code $LASTEXITCODE"
    }

    # 4. Append payload + 8-byte LE length + 8-byte magic 'KYUUINST' into releases\
    New-Item -ItemType Directory -Path $releasesDir -Force | Out-Null
    $setupName = "kYuutube-$Version-windows-x86_64-setup.exe"
    $setupPath = Join-Path $releasesDir $setupName

    $outStream = [IO.File]::Create($setupPath)
    try {
        $stubBytes = [IO.File]::OpenRead($stubExe)
        try { $stubBytes.CopyTo($outStream) } finally { $stubBytes.Dispose() }

        $payloadStream = [IO.File]::OpenRead($payloadGz)
        try {
            $payloadLen = [uint64]$payloadStream.Length
            $payloadStream.CopyTo($outStream)
        } finally {
            $payloadStream.Dispose()
        }

        $lenBytes = [BitConverter]::GetBytes($payloadLen)
        $magicBytes = [Text.Encoding]::ASCII.GetBytes('KYUUINST')
        $outStream.Write($lenBytes, 0, $lenBytes.Length)
        $outStream.Write($magicBytes, 0, $magicBytes.Length)
    } finally {
        $outStream.Dispose()
    }

    $setupHash = (Get-FileHash -LiteralPath $setupPath -Algorithm SHA256).Hash.ToLowerInvariant()
    "$setupHash  $setupName" | Set-Content -LiteralPath (Join-Path $releasesDir 'SHA256SUMS.txt') -Encoding ascii

    $setupSizeMiB = [Math]::Round((Get-Item -LiteralPath $setupPath).Length / 1MB, 2)
    $payloadSizeMiB = [Math]::Round((Get-Item -LiteralPath $payloadGz).Length / 1MB, 2)
    Write-Host "Standalone build staged in: $buildsDir"
    Write-Host "Installer created:          $setupPath ($setupSizeMiB MiB total, $payloadSizeMiB MiB compressed payload)"
} finally {
    if (Test-Path -LiteralPath $tempRoot) {
        Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
    }
}
