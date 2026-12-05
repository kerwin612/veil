<#
.SYNOPSIS
    Zero-admin installer / upgrader / uninstaller for Veil on Windows.

.DESCRIPTION
    Downloads the official portable Windows release bundle from GitHub Releases,
    verifies its SHA-256 checksum against SHA256SUMS.txt, extracts it into
    `%LOCALAPPDATA%\Veil` (preserving user config & third-party plugins in
    `%APPDATA%\veil-rs\veil`), adds it to the user PATH, and creates a Start Menu shortcut.

.EXAMPLE
    # Install latest GitHub release (one-liner):
    irm https://raw.githubusercontent.com/kerwin612/veil/main/install.ps1 | iex

    # Install a specific version:
    .\install.ps1 -Version v0.1.0

    # Offline / local test install from a packaged zip:
    .\install.ps1 -ZipPath .\dist\veil-v0.1.0-windows-x86_64.zip

    # Uninstall Veil cleanly (keeps user config unless -PurgeConfig is set):
    .\install.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [string]$Repo = "kerwin612/veil",
    [string]$Version = "latest",
    [string]$InstallDir = "",
    [string]$ZipPath = "",
    [switch]$NoPath,
    [switch]$NoShortcut,
    [switch]$Uninstall,
    [switch]$PurgeConfig
)

$ErrorActionPreference = "Stop"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

if (-not $InstallDir) {
    $InstallDir = Join-Path $env:LOCALAPPDATA "Veil"
}
$ShortcutPath = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Veil.lnk"

function Stop-RunningVeil {
    param([string]$TargetDir)
    $existingExe = Join-Path $TargetDir "veil.exe"
    if (Test-Path $existingExe) {
        try {
            & $existingExe quit 2>$null | Out-Null
            Start-Sleep -Milliseconds 600
        } catch {
            # Ignore if daemon is not running
        }
    }
    Stop-Process -Name `
        "veil", `
        "veil-plugin-agent-radar", `
        "veil-plugin-system-metrics", `
        "veil-plugin-busy-coder", `
        "veil-plugin-http-gateway" `
        -Force -ErrorAction SilentlyContinue
}

function Add-ToUserPath {
    param([string]$Dir)
    $current = [Environment]::GetEnvironmentVariable("Path", "User")
    $entries = @()
    if ($current) {
        $entries = $current -split ';' | Where-Object { $_ -and $_.Trim() -ne "" }
    }
    $normalized = $Dir.TrimEnd('\')
    $exists = $entries | Where-Object { $_.TrimEnd('\').Equals($normalized, [System.StringComparison]::OrdinalIgnoreCase) }
    if (-not $exists) {
        $next = (($entries + $normalized) -join ';')
        [Environment]::SetEnvironmentVariable("Path", $next, "User")
        if (-not ($env:Path -split ';' | Where-Object { $_.TrimEnd('\').Equals($normalized, [System.StringComparison]::OrdinalIgnoreCase) })) {
            $env:Path = "$normalized;$env:Path"
        }
        Write-Host "[OK] Added $normalized to user PATH" -ForegroundColor Green
    } else {
        Write-Host "[OK] User PATH already contains $normalized" -ForegroundColor DarkGray
    }
}

function Remove-FromUserPath {
    param([string]$Dir)
    $current = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $current) { return }
    $normalized = $Dir.TrimEnd('\')
    $filtered = $current -split ';' | Where-Object {
        $_ -and $_.Trim() -ne "" -and -not $_.TrimEnd('\').Equals($normalized, [System.StringComparison]::OrdinalIgnoreCase)
    }
    [Environment]::SetEnvironmentVariable("Path", ($filtered -join ';'), "User")
}

function New-StartMenuShortcut {
    param([string]$ExePath, [string]$LinkPath)
    $shell = New-Object -ComObject WScript.Shell
    $sc = $shell.CreateShortcut($LinkPath)
    $sc.TargetPath = $ExePath
    $sc.WorkingDirectory = Split-Path $ExePath -Parent
    $sc.IconLocation = "$ExePath,0"
    $sc.Description = "Veil - Ghost-Surface Runtime & AI Agent Telemetry Dashboard"
    $sc.Save()
    Write-Host "[OK] Created Start Menu shortcut -> $LinkPath" -ForegroundColor Green
}

if ($Uninstall) {
    Write-Host "Uninstalling Veil from $InstallDir ..." -ForegroundColor Yellow
    Stop-RunningVeil -TargetDir $InstallDir
    if (Test-Path $InstallDir) {
        Remove-Item -Recurse -Force $InstallDir
        Write-Host "[OK] Removed $InstallDir" -ForegroundColor Green
    }
    Remove-FromUserPath -Dir $InstallDir
    if (Test-Path $ShortcutPath) {
        Remove-Item -Force $ShortcutPath
        Write-Host "[OK] Removed Start Menu shortcut" -ForegroundColor Green
    }
    if ($PurgeConfig) {
        $cfgDir = Join-Path $env:APPDATA "veil-rs"
        if (Test-Path $cfgDir) {
            Remove-Item -Recurse -Force $cfgDir
            Write-Host "[OK] Purged user config & plugins at $cfgDir" -ForegroundColor Green
        }
    } else {
        Write-Host "[INFO] Preserved user config & third-party plugins in $(Join-Path $env:APPDATA 'veil-rs\veil') (use -PurgeConfig to delete)" -ForegroundColor DarkGray
    }
    Write-Host "Veil uninstalled." -ForegroundColor Green
    return
}

$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("veil-install-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Force -Path $tempDir | Out-Null

try {
    $archiveToExtract = $null
    $expectedAssetName = $null
    $sumsFile = $null

    if ($ZipPath) {
        $resolved = (Resolve-Path $ZipPath).Path
        if (-not (Test-Path $resolved)) {
            throw "Local zip not found: $ZipPath"
        }
        $archiveToExtract = $resolved
        $expectedAssetName = Split-Path $resolved -Leaf
        $siblingSums = Join-Path (Split-Path $resolved -Parent) "SHA256SUMS.txt"
        if (Test-Path $siblingSums) {
            $sumsFile = $siblingSums
        }
        Write-Host "[1/4] Using local archive: $archiveToExtract" -ForegroundColor Cyan
    } else {
        $headers = @{ "User-Agent" = "Veil-Installer" }
        $apiUrl = if ($Version -eq "latest") {
            "https://api.github.com/repos/$Repo/releases/latest"
        } else {
            "https://api.github.com/repos/$Repo/releases/tags/$Version"
        }

        Write-Host "[1/4] Querying GitHub release ($Repo @ $Version)..." -ForegroundColor Cyan
        $release = Invoke-RestMethod -Uri $apiUrl -Headers $headers
        $zipAsset = $release.assets | Where-Object { $_.name -like "veil-*-windows-x86_64.zip" } | Select-Object -First 1
        if (-not $zipAsset) {
            throw "No windows-x86_64.zip release asset found in $Repo ($($release.tag_name))."
        }

        $expectedAssetName = $zipAsset.name
        $archiveToExtract = Join-Path $tempDir $expectedAssetName
        Write-Host "[2/4] Downloading $($zipAsset.name) ($($release.tag_name))..." -ForegroundColor Cyan
        Invoke-WebRequest -Uri $zipAsset.browser_download_url -OutFile $archiveToExtract -Headers $headers -UseBasicParsing

        $sumsAsset = $release.assets | Where-Object { $_.name -eq "SHA256SUMS.txt" } | Select-Object -First 1
        if ($sumsAsset) {
            $sumsFile = Join-Path $tempDir "SHA256SUMS.txt"
            Invoke-WebRequest -Uri $sumsAsset.browser_download_url -OutFile $sumsFile -Headers $headers -UseBasicParsing
        }
    }

    if ($sumsFile -and (Test-Path $sumsFile)) {
        $actualHash = (Get-FileHash -Algorithm SHA256 $archiveToExtract).Hash.ToLower()
        $matchedLine = Get-Content $sumsFile | Where-Object { $_ -match ([regex]::Escape($expectedAssetName)) } | Select-Object -First 1
        if ($matchedLine) {
            $expectedHash = ($matchedLine.Trim() -split '\s+')[0].ToLower()
            if ($actualHash -ne $expectedHash) {
                throw "SHA-256 verification failed for $expectedAssetName! Expected $expectedHash, got $actualHash."
            }
            Write-Host "[OK] SHA-256 verified ($($actualHash.Substring(0, 12))...)" -ForegroundColor Green
        }
    }

    Write-Host "[3/4] Installing self-contained Veil bundle into $InstallDir ..." -ForegroundColor Cyan
    Stop-RunningVeil -TargetDir $InstallDir

    $extractDir = Join-Path $tempDir "extracted"
    Expand-Archive -Path $archiveToExtract -DestinationPath $extractDir -Force

    # Handle either flat-root zip or single top-level folder zip gracefully
    $sourceRoot = $extractDir
    if (-not (Test-Path (Join-Path $extractDir "veil.exe"))) {
        $subDirs = @(Get-ChildItem $extractDir -Directory)
        if ($subDirs.Count -eq 1 -and (Test-Path (Join-Path $subDirs[0].FullName "veil.exe"))) {
            $sourceRoot = $subDirs[0].FullName
        } else {
            throw "Invalid Veil release archive: veil.exe not found inside $archiveToExtract"
        }
    }

    if (Test-Path $InstallDir) {
        Remove-Item -Recurse -Force $InstallDir
    }
    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Copy-Item -Recurse -Force (Join-Path $sourceRoot "*") $InstallDir

    Write-Host "[4/4] Finalizing user environment..." -ForegroundColor Cyan
    if (-not $NoPath) {
        Add-ToUserPath -Dir $InstallDir
    }
    if (-not $NoShortcut) {
        New-StartMenuShortcut -ExePath (Join-Path $InstallDir "veil.exe") -LinkPath $ShortcutPath
    }

    Write-Host ""
    Write-Host "Veil installed successfully!" -ForegroundColor Green
    Write-Host "  Install Dir  : $InstallDir"
    Write-Host "  Launch GUI   : Start-Process `"$InstallDir\veil.exe`""
    Write-Host "  Verify CLI   : veil doctor"
    Write-Host "  Agent Hooks  : node `"$InstallDir\integrations\install.mjs`" --agent claude-code"
} finally {
    if (Test-Path $tempDir) {
        Remove-Item -Recurse -Force $tempDir -ErrorAction SilentlyContinue
    }
}
