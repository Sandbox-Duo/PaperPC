param(
    [Parameter(Mandatory = $true)]
    [string]$Source,
    [string]$BuildDir = '',
    [string]$Destination = ''
)

# Local-only installer for the optional RePKG CLI (MIT).
# It builds the user-supplied source locally (or copies an existing build
# directory) into PaperPC's tool directory. No binaries are stored in this repo.

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($Source)) {
    throw 'Pass the local RePKG source directory with -Source.'
}

$sourceRoot = (Resolve-Path -LiteralPath $Source).Path
$projectPath = Join-Path $sourceRoot 'RePKG\RePKG.csproj'
if (-not (Test-Path -LiteralPath $projectPath -PathType Leaf)) {
    throw "RePKG source not found: '$projectPath' is missing."
}
$licensePath = Join-Path $sourceRoot 'LICENSE'
if (-not (Test-Path -LiteralPath $licensePath -PathType Leaf)) {
    throw "RePKG LICENSE not found under '$sourceRoot'."
}
$noticesPath = Join-Path $sourceRoot 'THIRD-PARTY-NOTICES.txt'

$temporaryBuild = $null
if ([string]::IsNullOrWhiteSpace($BuildDir)) {
    $dotnet = Get-Command dotnet -ErrorAction SilentlyContinue
    if (-not $dotnet) {
        throw 'dotnet SDK was not found; install .NET SDK or pass -BuildDir with an existing RePKG build.'
    }
    $temporaryBuild = Join-Path ([System.IO.Path]::GetTempPath()) ("paperpc-repkg-build-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $temporaryBuild -Force | Out-Null
    Write-Host "Building local RePKG release from '$sourceRoot'..."
    & dotnet build $projectPath -c Release -o $temporaryBuild --nologo
    if ($LASTEXITCODE -ne 0) {
        Remove-Item -LiteralPath $temporaryBuild -Recurse -Force -ErrorAction SilentlyContinue
        throw "RePKG local build failed with exit code $LASTEXITCODE."
    }
    $BuildDir = $temporaryBuild
}
else {
    $BuildDir = (Resolve-Path -LiteralPath $BuildDir).Path
}

try {
    $builtExe = Join-Path $BuildDir 'RePKG.exe'
    if (-not (Test-Path -LiteralPath $builtExe -PathType Leaf)) {
        throw "RePKG.exe not found in '$BuildDir'. Build the project first or omit -BuildDir."
    }

    if ([string]::IsNullOrWhiteSpace($Destination)) {
        if ([string]::IsNullOrWhiteSpace($env:APPDATA)) {
            throw 'APPDATA is not defined; pass -Destination with an explicit directory.'
        }
        $Destination = Join-Path $env:APPDATA 'PaperPC\tools\repkg'
    }
    $Destination = [System.IO.Path]::GetFullPath($Destination)
    if (Test-Path -LiteralPath $Destination -PathType Leaf) {
        $Destination = Split-Path -Parent $Destination
    }

    $running = @(Get-Process -Name 'RePKG' -ErrorAction SilentlyContinue)
    if ($running.Count -gt 0) {
        $pids = ($running | ForEach-Object { $_.Id }) -join ', '
        throw "RePKG is running (PID: $pids). Wait for it to finish before installing or updating."
    }

    if (-not (Test-Path -LiteralPath $Destination -PathType Container)) {
        New-Item -ItemType Directory -Path $Destination -Force | Out-Null
    }

    Get-ChildItem -LiteralPath $BuildDir -File | Where-Object { $_.Extension -ne '.pdb' } | ForEach-Object {
        Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $Destination $_.Name) -Force
    }
    Copy-Item -LiteralPath $licensePath -Destination (Join-Path $Destination 'LICENSE') -Force
    if (Test-Path -LiteralPath $noticesPath -PathType Leaf) {
        Copy-Item -LiteralPath $noticesPath -Destination (Join-Path $Destination 'THIRD-PARTY-NOTICES.txt') -Force
    }

    $exe = Join-Path $Destination 'RePKG.exe'
    $hash = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash
    Write-Host ("Installed RePKG CLI in: {0}" -f $Destination)
    Write-Host ("RePKG.exe SHA256={0}" -f $hash)
    Write-Host ("License copied next to the executable: {0}" -f (Join-Path $Destination 'LICENSE'))
    Write-Host 'RePKG was not started and no wallpaper was converted. Use paperpc convert <file.pkg> or the UI.'
}
finally {
    if ($temporaryBuild -and (Test-Path -LiteralPath $temporaryBuild)) {
        Remove-Item -LiteralPath $temporaryBuild -Recurse -Force -ErrorAction SilentlyContinue
    }
}
