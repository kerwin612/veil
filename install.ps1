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
        "veil-gui", `
        "veil-plugin-agent-radar", `
        "veil-plugin-system-metrics", `
        "veil-plugin-busy-coder", `
        "veil-plugin-http-gateway" `
        -Force -ErrorAction SilentlyContinue
}

function Join-UserPathEntry {
    param([string]$CurrentPath, [string]$Dir)
    $entries = @()
    if ($CurrentPath) {
        $entries = @($CurrentPath -split ';' | Where-Object { $_ -and $_.Trim() -ne "" })
    }
    $normalized = $Dir.TrimEnd('\')
    $exists = @($entries | Where-Object { $_.TrimEnd('\').Equals($normalized, [System.StringComparison]::OrdinalIgnoreCase) })
    if ($exists.Count -gt 0) {
        return [pscustomobject]@{ Changed = $false; Path = ($entries -join ';') }
    }
    $next = (@($entries) + $normalized) -join ';'
    return [pscustomobject]@{ Changed = $true; Path = $next }
}

function Remove-UserPathEntry {
    param([string]$CurrentPath, [string]$Dir)
    if (-not $CurrentPath) { return "" }
    $normalized = $Dir.TrimEnd('\')
    $filtered = @($CurrentPath -split ';' | Where-Object {
        $_ -and $_.Trim() -ne "" -and -not $_.TrimEnd('\').Equals($normalized, [System.StringComparison]::OrdinalIgnoreCase)
    })
    return ($filtered -join ';')
}

function Add-ToUserPath {
    param([string]$Dir)
    $current = [Environment]::GetEnvironmentVariable("Path", "User")
    $normalized = $Dir.TrimEnd('\')
    $res = Join-UserPathEntry -CurrentPath $current -Dir $Dir
    if ($res.Changed) {
        [Environment]::SetEnvironmentVariable("Path", $res.Path, "User")
        if (-not @($env:Path -split ';' | Where-Object { $_.TrimEnd('\').Equals($normalized, [System.StringComparison]::OrdinalIgnoreCase) }).Count) {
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
    $next = Remove-UserPathEntry -CurrentPath $current -Dir $Dir
    [Environment]::SetEnvironmentVariable("Path", $next, "User")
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

$UninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Veil"

function Notify-ShellChanged {
    try {
        Add-Type -Namespace VeilShell -Name Native -MemberDefinition @"
[System.Runtime.InteropServices.DllImport("shell32.dll")]
public static extern void SHChangeNotify(int wEventId, uint uFlags, System.IntPtr dwItem1, System.IntPtr dwItem2);
"@ -ErrorAction SilentlyContinue | Out-Null
        [VeilShell.Native]::SHChangeNotify(0x08000000, 0, [System.IntPtr]::Zero, [System.IntPtr]::Zero)
    } catch {
        # Best-effort Start Menu / Explorer shell cache refresh
    }
}

function Register-WindowsUninstallEntry {
    param([string]$TargetDir, [string]$DisplayVersion, [string]$LinkPath)
    $exePath = Join-Path $TargetDir "veil-gui.exe"
    $uninstallScript = Join-Path $TargetDir "uninstall.ps1"
    $scriptBody = @"
`$ErrorActionPreference = 'SilentlyContinue'
`$exe = Join-Path '$TargetDir' 'veil.exe'
if (Test-Path `$exe) { & `$exe quit 2>`$null | Out-Null; Start-Sleep -Milliseconds 600 }
Stop-Process -Name 'veil','veil-gui','veil-plugin-agent-radar','veil-plugin-system-metrics','veil-plugin-busy-coder','veil-plugin-http-gateway' -Force -ErrorAction SilentlyContinue
Remove-Item -Path '$LinkPath' -Force -ErrorAction SilentlyContinue
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Veil' -ErrorAction SilentlyContinue
Remove-Item -Path '$UninstallRegPath' -Recurse -Force -ErrorAction SilentlyContinue
`$cur = [Environment]::GetEnvironmentVariable('Path', 'User')
if (`$cur) {
    `$norm = '$TargetDir'.TrimEnd('\')
    `$kept = (@(`$cur -split ';' | Where-Object { `$_ -and `$_.Trim() -ne '' -and -not `$_.TrimEnd('\').Equals(`$norm, [System.StringComparison]::OrdinalIgnoreCase) })) -join ';'
    [Environment]::SetEnvironmentVariable('Path', `$kept, 'User')
}
Start-Process -FilePath 'cmd.exe' -ArgumentList '/c ping 127.0.0.1 -n 2 >nul & rmdir /s /q "$TargetDir"' -WindowStyle Hidden
"@
    [System.IO.File]::WriteAllText($uninstallScript, $scriptBody, (New-Object System.Text.UTF8Encoding($false)))

    $sizeKb = 0
    try {
        $bytes = (Get-ChildItem -Path $TargetDir -Recurse -File | Measure-Object -Property Length -Sum).Sum
        $sizeKb = [int][Math]::Ceiling(($bytes) / 1024.0)
    } catch { }

    New-Item -Path $UninstallRegPath -Force | Out-Null
    Set-ItemProperty -Path $UninstallRegPath -Name "DisplayName" -Value "Veil"
    Set-ItemProperty -Path $UninstallRegPath -Name "DisplayVersion" -Value $DisplayVersion
    Set-ItemProperty -Path $UninstallRegPath -Name "Publisher" -Value "Veil"
    Set-ItemProperty -Path $UninstallRegPath -Name "DisplayIcon" -Value "$exePath,0"
    Set-ItemProperty -Path $UninstallRegPath -Name "InstallLocation" -Value $TargetDir
    Set-ItemProperty -Path $UninstallRegPath -Name "InstallDate" -Value (Get-Date -Format "yyyyMMdd")
    Set-ItemProperty -Path $UninstallRegPath -Name "URLInfoAbout" -Value "https://github.com/kerwin612/veil"
    Set-ItemProperty -Path $UninstallRegPath -Name "UninstallString" -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$uninstallScript`""
    Set-ItemProperty -Path $UninstallRegPath -Name "NoModify" -Type DWord -Value 1
    Set-ItemProperty -Path $UninstallRegPath -Name "NoRepair" -Type DWord -Value 1
    if ($sizeKb -gt 0) {
        Set-ItemProperty -Path $UninstallRegPath -Name "EstimatedSize" -Type DWord -Value $sizeKb
    }
    Write-Host "[OK] Registered in Windows Installed Apps (HKCU\...\Uninstall\Veil)" -ForegroundColor Green
    Notify-ShellChanged
}

function Unregister-WindowsUninstallEntry {
    if (Test-Path $UninstallRegPath) {
        Remove-Item -Path $UninstallRegPath -Recurse -Force -ErrorAction SilentlyContinue
        Write-Host "[OK] Removed Windows Installed Apps registration" -ForegroundColor Green
        Notify-ShellChanged
    }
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
    Unregister-WindowsUninstallEntry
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
        $guiExe = Join-Path $InstallDir "veil-gui.exe"
        if (-not (Test-Path $guiExe)) { $guiExe = Join-Path $InstallDir "veil.exe" }
        New-StartMenuShortcut -ExePath $guiExe -LinkPath $ShortcutPath
    }
    $resolvedVersion = "0.2.9"
    if ($expectedAssetName -and $expectedAssetName -match 'veil-v?([0-9]+\.[0-9]+\.[0-9]+)') {
        $resolvedVersion = $Matches[1]
    } elseif ($Version -and $Version -ne "latest") {
        $resolvedVersion = $Version.TrimStart('v')
    }
    Register-WindowsUninstallEntry -TargetDir $InstallDir -DisplayVersion $resolvedVersion -LinkPath $ShortcutPath

    Write-Host ""
    Write-Host "Veil installed successfully!" -ForegroundColor Green
    Write-Host "  Install Dir  : $InstallDir"
    Write-Host "  Launch GUI   : Start-Process `"$InstallDir\veil-gui.exe`"   (or simply run: veil)"
    Write-Host "  Verify CLI   : veil doctor"
    Write-Host "  Agent Hooks  : node `"$InstallDir\integrations\install.mjs`" --agent claude-code"
} finally {
    if (Test-Path $tempDir) {
        Remove-Item -Recurse -Force $tempDir -ErrorAction SilentlyContinue
    }
}
