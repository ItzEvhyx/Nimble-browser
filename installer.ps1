# Nimble Browser automated installer / updater / uninstaller for Windows PowerShell.
# Keep this file ASCII-only for Windows PowerShell 5.1 compatibility.
#
# Usage:
#   Install / Update: irm https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.ps1 | iex
#   Uninstall:        .\installer.ps1 -Uninstall
param(
    [switch]$Uninstall,
    [switch]$Purge,
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"

$Repo = "ItzEvhyx/Nimble-browser"
$FallbackVersion = "v0.1.0-beta.1"
$InstallDir = Join-Path $env:USERPROFILE ".local\bin"
$ExePath = Join-Path $InstallDir "nimble.exe"
$AssetTarget = "x86_64-pc-windows-msvc"
$UninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NimbleBrowser"
$StartMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Nimble.lnk"

function Stop-RunningNimble {
    try {
        Get-Process -Name "nimble" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 250
    } catch {
        # Best-effort stop before replacing or removing binary.
    }
}

if ($Uninstall) {
    Write-Host "Uninstalling Nimble Browser..." -ForegroundColor Cyan
    Stop-RunningNimble
    if (Test-Path $ExePath) { Remove-Item -Path $ExePath -Force -ErrorAction SilentlyContinue }
    if (Test-Path $StartMenuShortcut) { Remove-Item -Path $StartMenuShortcut -Force -ErrorAction SilentlyContinue }
    if (Test-Path $UninstallRegPath) { Remove-Item -Path $UninstallRegPath -Recurse -Force -ErrorAction SilentlyContinue }
    if ($Purge) {
        $DataDir = Join-Path $env:APPDATA "io.github.itzevhyx.nimble"
        $LocalDataDir = Join-Path $env:LOCALAPPDATA "io.github.itzevhyx.nimble"
        if (Test-Path $DataDir) { Remove-Item -Path $DataDir -Recurse -Force -ErrorAction SilentlyContinue }
        if (Test-Path $LocalDataDir) { Remove-Item -Path $LocalDataDir -Recurse -Force -ErrorAction SilentlyContinue }
    }
    Write-Host ""
    Write-Host "Nimble Browser has been uninstalled." -ForegroundColor Green
    if (-not $Purge) {
        Write-Host "Your browsing profile was kept intact. Re-run with -Uninstall -Purge to delete profile data too."
    }
    exit 0
}

function Get-TargetRelease {
    param([string]$RequestedVersion)
    $Headers = @{ "User-Agent" = "nimble-installer" }
    if ($RequestedVersion) {
        try {
            return Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/tags/$RequestedVersion" -Headers $Headers
        } catch {
            return $null
        }
    }
    try {
        $Latest = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases/latest" -Headers $Headers
        if ($Latest -and $Latest.assets) { return $Latest }
    } catch {
        # During Beta, releases are marked as pre-releases which /releases/latest omits.
    }
    try {
        $List = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases?per_page=1" -Headers $Headers
        if ($List -and $List.Count -gt 0) { return $List[0] }
    } catch {
        return $null
    }
    return $null
}

function Verify-DownloadSha256 {
    param([string]$FilePath, [string]$ShaUrl)
    if (-not $ShaUrl) { return }
    try {
        $ShaText = (Invoke-RestMethod -Uri $ShaUrl -Headers @{ "User-Agent" = "nimble-installer" }).ToString().Trim()
        $Expected = ($ShaText -split '\s+')[0].ToLowerInvariant()
        $Actual = (Get-FileHash -Path $FilePath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($Expected -and ($Expected -ne $Actual)) {
            throw "Checksum mismatch! Expected $Expected, got $Actual."
        }
    } catch {
        if ($_.Exception.Message -like "Checksum mismatch*") {
            throw
        }
    }
}

function Ensure-UserPathContains {
    param([string]$Dir)
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not $UserPath) { $UserPath = "" }
    $Parts = $UserPath -split ";" | Where-Object { $_ -ne "" }
    if ($Parts -notcontains $Dir) {
        $NewPath = if ($UserPath) { "$UserPath;$Dir" } else { $Dir }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        $env:Path = "$env:Path;$Dir"
    }
}

function Create-StartMenuShortcut {
    param([string]$TargetExe)
    try {
        $StartMenuDir = Split-Path -Parent $StartMenuShortcut
        if (Test-Path $StartMenuDir) {
            $Shell = New-Object -ComObject WScript.Shell
            $Shortcut = $Shell.CreateShortcut($StartMenuShortcut)
            $Shortcut.TargetPath = $TargetExe
            $Shortcut.WorkingDirectory = Split-Path -Parent $TargetExe
            $Shortcut.IconLocation = "$TargetExe,0"
            $Shortcut.Description = "Nimble - Lightweight keyboard-first desktop browser"
            $Shortcut.Save()
        }
    } catch {
        # Optional Start Menu shortcut.
    }
}

function Register-UninstallEntry {
    param([string]$DisplayVersion)
    try {
        New-Item -Path $UninstallRegPath -Force | Out-Null
        Set-ItemProperty -Path $UninstallRegPath -Name "DisplayName" -Value "Nimble Browser (Beta)"
        Set-ItemProperty -Path $UninstallRegPath -Name "DisplayVersion" -Value $DisplayVersion
        Set-ItemProperty -Path $UninstallRegPath -Name "Publisher" -Value "Nimble Browser"
        Set-ItemProperty -Path $UninstallRegPath -Name "DisplayIcon" -Value "$ExePath,0"
        Set-ItemProperty -Path $UninstallRegPath -Name "InstallLocation" -Value $InstallDir
        Set-ItemProperty -Path $UninstallRegPath -Name "NoModify" -Type DWord -Value 1
        Set-ItemProperty -Path $UninstallRegPath -Name "NoRepair" -Type DWord -Value 1
        $UninstCmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -Command `"irm https://raw.githubusercontent.com/$Repo/main/installer.ps1 -OutFile `$env:TEMP\nimble-uninst.ps1; & `$env:TEMP\nimble-uninst.ps1 -Uninstall`""
        Set-ItemProperty -Path $UninstallRegPath -Name "UninstallString" -Value $UninstCmd
    } catch {
        # Best-effort registry entry.
    }
}

Write-Host "Installing Nimble Browser (Beta) for Windows..." -ForegroundColor Cyan

if (-not (Test-Path $InstallDir)) {
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
}

$Release = Get-TargetRelease -RequestedVersion $Version
$Tag = if ($Version) { $Version } elseif ($Release -and $Release.tag_name) { $Release.tag_name.ToString().Trim() } else { $FallbackVersion }

$AssetUrl = ""
$ShaUrl = ""
if ($Release -and $Release.assets) {
    $ArchiveAsset = $Release.assets | Where-Object { $_.name -like "nimble-*$AssetTarget.zip" -and $_.name -notlike "*.sha256" } | Select-Object -First 1
    if ($ArchiveAsset) { $AssetUrl = $ArchiveAsset.browser_download_url }
    $ShaAsset = $Release.assets | Where-Object { $_.name -like "nimble-*$AssetTarget.zip.sha256" } | Select-Object -First 1
    if ($ShaAsset) { $ShaUrl = $ShaAsset.browser_download_url }
}

if (-not $AssetUrl) {
    $AssetUrl = "https://github.com/$Repo/releases/download/$Tag/nimble-$Tag-$AssetTarget.zip"
    $ShaUrl = "$AssetUrl.sha256"
}

$TmpDir = Join-Path $env:TEMP ("nimble-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $ZipPath = Join-Path $TmpDir "nimble.zip"
    Write-Host "Downloading Nimble $Tag ($AssetTarget)..."
    Invoke-WebRequest -Uri $AssetUrl -OutFile $ZipPath -UseBasicParsing
    Verify-DownloadSha256 -FilePath $ZipPath -ShaUrl $ShaUrl

    $ExtractDir = Join-Path $TmpDir "extract"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $FoundExe = Get-ChildItem -Path $ExtractDir -Filter "nimble.exe" -Recurse | Select-Object -First 1
    if (-not $FoundExe) {
        throw "nimble.exe not found inside release archive."
    }

    Stop-RunningNimble
    Copy-Item -Path $FoundExe.FullName -Destination $ExePath -Force
    Ensure-UserPathContains -Dir $InstallDir
    Create-StartMenuShortcut -TargetExe $ExePath
    Register-UninstallEntry -DisplayVersion ($Tag.TrimStart("v"))

    Write-Host ""
    Write-Host "Nimble $Tag installed to $ExePath" -ForegroundColor Green
    Write-Host "Start Menu shortcut created. Open a new terminal and run 'nimble' or launch Nimble from Start."
} finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
