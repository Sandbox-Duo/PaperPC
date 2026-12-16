param(
    [Parameter(Mandatory = $true)]
    [string]$Source,
    [string]$Destination = '',
    [switch]$Build
)

# Local-only installer for the Notchtiva managed plugin (ADR 0020).
# It copies the release executable and LICENSE from the user-supplied source
# tree into the PaperPC plugin directory. No binaries are stored in this repo.

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($Source)) {
    throw 'Pass the local Notchtiva source directory with -Source.'
}

$sourceRoot = (Resolve-Path -LiteralPath $Source).Path
$manifestPath = Join-Path $sourceRoot 'src-tauri\tauri.conf.json'
if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
    throw "Notchtiva source not found: '$manifestPath' is missing."
}
$licensePath = Join-Path $sourceRoot 'LICENSE'
if (-not (Test-Path -LiteralPath $licensePath -PathType Leaf)) {
    throw "Notchtiva LICENSE not found under '$sourceRoot'; keep the license with the source."
}

$manifest = Get-Content -Raw -LiteralPath $manifestPath | ConvertFrom-Json
if ($manifest.productName -ne 'Notchtiva') {
    throw "Unexpected productName in '$manifestPath' (expected Notchtiva)."
}

$releaseExe = Join-Path $sourceRoot 'src-tauri\target\release\notchtiva.exe'
if ($Build) {
    $npm = Get-Command npm -ErrorAction SilentlyContinue
    if (-not $npm) {
        throw 'npm was not found; build Notchtiva manually or install Node.js first.'
    }
    Write-Host 'Building Notchtiva release executable locally (no bundle)...'
    Push-Location -LiteralPath $sourceRoot
    try {
        & npm run tauri build -- --no-bundle
        if ($LASTEXITCODE -ne 0) {
            throw "Notchtiva local build failed with exit code $LASTEXITCODE."
        }
    }
    finally {
        Pop-Location
    }
}
if (-not (Test-Path -LiteralPath $releaseExe -PathType Leaf)) {
    throw "Notchtiva release build not found at '$releaseExe'. Build it first or pass -Build."
}

if ([string]::IsNullOrWhiteSpace($Destination)) {
    if ([string]::IsNullOrWhiteSpace($env:APPDATA)) {
        throw 'APPDATA is not defined; pass -Destination with an explicit executable path.'
    }
    $Destination = Join-Path $env:APPDATA 'PaperPC\plugins\notchtiva\notchtiva.exe'
}
elseif (Test-Path -LiteralPath $Destination -PathType Container) {
    $Destination = Join-Path $Destination 'notchtiva.exe'
}
$Destination = [System.IO.Path]::GetFullPath($Destination)

$destinationKey = $Destination.ToLowerInvariant()
$running = @(Get-Process -Name 'notchtiva' -ErrorAction SilentlyContinue)
$conflicts = @()
foreach ($process in $running) {
    $runningPath = $null
    try {
        $runningPath = $process.Path
    }
    catch {
        $runningPath = $null
    }
    if ([string]::IsNullOrWhiteSpace($runningPath) -or
        ([System.IO.Path]::GetFullPath($runningPath).ToLowerInvariant() -eq $destinationKey)) {
        $conflicts += $process
    }
}
if ($conflicts.Count -gt 0) {
    $pids = ($conflicts | ForEach-Object { $_.Id }) -join ', '
    throw "Notchtiva is running from the install destination (PID: $pids). Close it before installing or updating the executable."
}
if ($running.Count -gt 0) {
    $pids = ($running | ForEach-Object { $_.Id }) -join ', '
    Write-Warning "Notchtiva is currently running (PID: $pids); close standalone instances before activating it in PaperPC."
}

$destinationDir = Split-Path -Parent $Destination
if (-not (Test-Path -LiteralPath $destinationDir -PathType Container)) {
    New-Item -ItemType Directory -Path $destinationDir -Force | Out-Null
}

Copy-Item -LiteralPath $releaseExe -Destination $Destination -Force
$installedLicense = Join-Path $destinationDir 'LICENSE'
Copy-Item -LiteralPath $licensePath -Destination $installedLicense -Force

$exeInfo = Get-Item -LiteralPath $Destination
$hash = (Get-FileHash -LiteralPath $Destination -Algorithm SHA256).Hash
Write-Host ("Installed Notchtiva {0}: {1}" -f $manifest.version, $exeInfo.FullName)
Write-Host ("Length={0} | ProductVersion={1} | SHA256={2}" -f `
    $exeInfo.Length, $exeInfo.VersionInfo.ProductVersion, $hash)
Write-Host ("License copied next to the executable: {0}" -f $installedLicense)

if (-not [string]::IsNullOrWhiteSpace($env:PAPERPC_NOTCHTIVA_EXE)) {
    Write-Warning ("PAPERPC_NOTCHTIVA_EXE is set to '{0}'; PaperPC uses that override instead of the default path." -f $env:PAPERPC_NOTCHTIVA_EXE)
}

Write-Host 'Notchtiva was not started. Activate it explicitly in PaperPC > Plugins.'
