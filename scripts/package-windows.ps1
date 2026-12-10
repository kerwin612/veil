<#
.SYNOPSIS
    Stages and packages a self-contained portable Windows release bundle for Veil.

.DESCRIPTION
    Produces a clean, VS Code / Obsidian style portable bundle where:
      - The root folder contains ONLY `veil.exe`, docs, `plugins/`, and `integrations/`.
      - Every official plugin lives inside its own self-contained `plugins/<id>/` folder
        with its own `plugin.toml`, native `.exe` (if any), and declarative TOML assets.
      - Dragging a plugin folder in installs it; deleting it uninstalls it.

.EXAMPLE
    .\scripts\package-windows.ps1 -Version v0.1.0
    .\scripts\package-windows.ps1 -Version v0.1.0 -SkipBuild
#>
[CmdletBinding()]
param(
    [string]$Version = "",
    [switch]$SkipBuild,
    [string]$OutputDir = "dist"
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

if (-not $Version) {
    $cargoToml = Get-Content (Join-Path $RepoRoot "Cargo.toml") -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = "v$($Matches[1])"
    } else {
        $Version = "v0.1.0-dev"
    }
}

if (-not $SkipBuild) {
    Write-Host "[1/4] Building workspace release binaries..." -ForegroundColor Cyan
    cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release --workspace failed with exit code $LASTEXITCODE"
    }
}

$bundleName = "veil-$Version-windows-x86_64"
$distRoot = if ([System.IO.Path]::IsPathRooted($OutputDir)) { $OutputDir } else { Join-Path $RepoRoot $OutputDir }
$stage = Join-Path $distRoot $bundleName

Write-Host "[2/4] Staging self-contained portable bundle at $stage ..." -ForegroundColor Cyan
if (Test-Path $stage) {
    Remove-Item -Recurse -Force $stage
}
New-Item -ItemType Directory -Force -Path $stage | Out-Null

# Core CLI + GUI daemon binaries at bundle root
$releaseDir = Join-Path $RepoRoot "target\release"
Copy-Item (Join-Path $releaseDir "veil.exe") $stage
Copy-Item (Join-Path $releaseDir "veil-gui.exe") $stage

# Self-contained official plugin bundles under plugins/<id>/
$bundledPlugins = @(
    @{ Id = "agent-radar";    Exe = "veil-plugin-agent-radar.exe";    Extra = @() },
    @{ Id = "system-metrics"; Exe = "veil-plugin-system-metrics.exe"; Extra = @() },
    @{ Id = "busy-coder";     Exe = "veil-plugin-busy-coder.exe";     Extra = @("layouts") },
    @{ Id = "http-gateway";   Exe = "veil-plugin-http-gateway.exe";   Extra = @() },
    @{ Id = "minimal-hud";    Exe = $null;                            Extra = @("*.toml") },
    @{ Id = "away-notice";    Exe = $null;                            Extra = @("*.toml") },
    @{ Id = "cat-paw";        Exe = $null;                            Extra = @("*.toml") },
    @{ Id = "cyber-stage";    Exe = $null;                            Extra = @("layouts") }
)

$pluginsDst = Join-Path $stage "plugins"
foreach ($p in $bundledPlugins) {
    $srcDir = Join-Path $RepoRoot ("plugins\" + $p.Id)
    $dstDir = Join-Path $pluginsDst $p.Id
    New-Item -ItemType Directory -Force -Path $dstDir | Out-Null

    Copy-Item (Join-Path $srcDir "plugin.toml") $dstDir

    if ($p.Exe) {
        $exeSrc = Join-Path $releaseDir $p.Exe
        if (-not (Test-Path $exeSrc)) {
            throw "Missing compiled plugin binary: $exeSrc (run without -SkipBuild first)"
        }
        Copy-Item $exeSrc $dstDir
    }

    foreach ($extra in $p.Extra) {
        $extraPath = Join-Path $srcDir $extra
        if ($extra.Contains("*")) {
            Copy-Item $extraPath $dstDir
        } elseif (Test-Path $extraPath -PathType Container) {
            Copy-Item -Recurse $extraPath (Join-Path $dstDir $extra)
        }
    }
}

# Official Agent-side push integrations (excluding internal test harness)
$intDst = Join-Path $stage "integrations"
Copy-Item -Recurse (Join-Path $RepoRoot "integrations") $intDst
$testHarness = Join-Path $intDst "test-hooks.mjs"
if (Test-Path $testHarness) {
    Remove-Item -Force $testHarness
}

# Top-level docs & dual licenses
Copy-Item (Join-Path $RepoRoot "README.md") $stage
Copy-Item (Join-Path $RepoRoot "LICENSE-MIT") $stage
Copy-Item (Join-Path $RepoRoot "LICENSE-APACHE") $stage

# Create flat-root portable ZIP archive + SHA256SUMS.txt
Write-Host "[3/4] Compressing archive and generating SHA256SUMS.txt..." -ForegroundColor Cyan
$zipPath = Join-Path $distRoot "$bundleName.zip"
if (Test-Path $zipPath) {
    Remove-Item -Force $zipPath
}
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zipPath -Force

$hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash.ToLower()
$sumsPath = Join-Path $distRoot "SHA256SUMS.txt"
"$hash  $bundleName.zip" | Out-File -Encoding ascii -FilePath $sumsPath

Write-Host "[4/4] Package ready:" -ForegroundColor Green
Write-Host "  Bundle : $zipPath"
Write-Host "  SHA256 : $hash"
Write-Host "  Sums   : $sumsPath"
