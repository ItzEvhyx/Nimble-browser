# Nimble Browser automated installer / updater / uninstaller for Windows PowerShell.
# Keep this file ASCII-only for Windows PowerShell 5.1 compatibility.
#
# Usage:
#   Install / Update: irm https://raw.githubusercontent.com/ItzEvhyx/Nimble-browser/main/installer.ps1 | iex
#   Uninstall:        .\installer.ps1 -Uninstall
param(
    [switch]$Uninstall,
    [switch]$Purge,
    [switch]$NoLaunch,
    [string]$Version = ""
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
    # Ignore when SecurityProtocol is managed by the runtime.
}

$Repo = "ItzEvhyx/Nimble-browser"
$FallbackVersion = "v1.0.5"
$InstallDir = Join-Path $env:USERPROFILE ".local\bin"
$ExePath = Join-Path $InstallDir "nimble.exe"
$AssetTarget = "x86_64-pc-windows-msvc"
$UninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble-Local"
$LegacyUninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NimbleBrowser"
$NsisUninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble"
$StartMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Nimble.lnk"

function Stop-RunningNimble {
    try {
        Get-Process -Name "nimble" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 250
    } catch {
        # Best-effort stop before replacing or removing binary.
    }
}

function Unregister-BrowserAssociations {
    try {
        Remove-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name "Nimble" -ErrorAction SilentlyContinue
        Remove-Item -Path "HKCU:\Software\Clients\StartMenuInternet\Nimble" -Recurse -Force -ErrorAction SilentlyContinue
        Remove-Item -Path "HKCU:\Software\Classes\NimbleHTML" -Recurse -Force -ErrorAction SilentlyContinue
    } catch {
        # Best-effort cleanup.
    }
}

if ($Uninstall) {
    Write-Host "Uninstalling Nimble Browser..." -ForegroundColor Cyan
    Stop-RunningNimble
    if (Test-Path $ExePath) { Remove-Item -Path $ExePath -Force -ErrorAction SilentlyContinue }
    if (Test-Path $StartMenuShortcut) { Remove-Item -Path $StartMenuShortcut -Force -ErrorAction SilentlyContinue }
    if (Test-Path $UninstallRegPath) { Remove-Item -Path $UninstallRegPath -Recurse -Force -ErrorAction SilentlyContinue }
    if (Test-Path $LegacyUninstallRegPath) { Remove-Item -Path $LegacyUninstallRegPath -Recurse -Force -ErrorAction SilentlyContinue }
    Unregister-BrowserAssociations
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
        # The releases list also includes prereleases.
    }
    try {
        $List = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases?per_page=1" -Headers $Headers
        if ($List -and $List.Count -gt 0) { return $List[0] }
    } catch {
        return $null
    }
    return $null
}

function Get-ExpectedSha256 {
    param([string]$ShaUrl)
    if (-not $ShaUrl) { return "" }
    $Client = $null
    try {
        $Client = New-Object System.Net.WebClient
        $Client.Headers.Add("User-Agent", "nimble-installer")
        $ShaText = $Client.DownloadString($ShaUrl)
        if ($ShaText) {
            $Candidate = ($ShaText.Trim() -split '\s+')[0].ToLowerInvariant()
            if ($Candidate -match '^[0-9a-f]{64}$') {
                return $Candidate
            }
        }
    } catch {
        # Best-effort checksum lookup; fall back to Invoke-WebRequest below.
    } finally {
        if ($Client) { $Client.Dispose() }
    }
    try {
        $Resp = Invoke-WebRequest -Uri $ShaUrl -Headers @{ "User-Agent" = "nimble-installer" } -UseBasicParsing
        $Content = $Resp.Content
        if ($Content -is [byte[]]) {
            $Content = [System.Text.Encoding]::UTF8.GetString($Content)
        }
        if ($Content) {
            $Candidate = ($Content.ToString().Trim() -split '\s+')[0].ToLowerInvariant()
            if ($Candidate -match '^[0-9a-f]{64}$') {
                return $Candidate
            }
        }
    } catch {
        # Ignore if checksum asset is unavailable.
    }
    return ""
}

function Test-ZipHeader {
    param([string]$FilePath)
    if (-not (Test-Path $FilePath)) { return $false }
    $Stream = $null
    try {
        $Stream = [System.IO.File]::OpenRead($FilePath)
        if ($Stream.Length -lt 4) { return $false }
        $Buf = New-Object byte[] 2
        $Read = $Stream.Read($Buf, 0, 2)
        return ($Read -eq 2 -and $Buf[0] -eq 0x50 -and $Buf[1] -eq 0x4B)
    } catch {
        return $false
    } finally {
        if ($Stream) { $Stream.Dispose() }
    }
}

function Download-FileReliable {
    param([string]$Url, [string]$OutFile)
    if (Test-Path $OutFile) {
        Remove-Item -Path $OutFile -Force -ErrorAction SilentlyContinue
    }
    $CurlCmd = Get-Command "curl.exe" -ErrorAction SilentlyContinue
    if ($CurlCmd) {
        & $CurlCmd.Source -fsSL --retry 3 --retry-delay 2 -A "nimble-installer" -o $OutFile $Url
        if ($LASTEXITCODE -eq 0 -and (Test-Path $OutFile)) {
            return
        }
        if (Test-Path $OutFile) {
            Remove-Item -Path $OutFile -Force -ErrorAction SilentlyContinue
        }
    }
    $Client = $null
    try {
        $Client = New-Object System.Net.WebClient
        $Client.Headers.Add("User-Agent", "nimble-installer")
        $Client.DownloadFile($Url, $OutFile)
    } finally {
        if ($Client) { $Client.Dispose() }
    }
}

function Ensure-WebView2Runtime {
    $Wv2Keys = @(
        "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        "HKLM:\SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        "HKCU:\Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
    )
    foreach ($Key in $Wv2Keys) {
        if (Test-Path $Key) {
            $Pv = (Get-ItemProperty -Path $Key -Name "pv" -ErrorAction SilentlyContinue).pv
            if ($Pv -and $Pv -ne "0.0.0.0") {
                return
            }
        }
    }
    Write-Host "Microsoft Edge WebView2 Runtime not detected. Installing prerequisite runtime..." -ForegroundColor Yellow
    $Bootstrap = Join-Path $env:TEMP "MicrosoftEdgeWebview2Setup.exe"
    try {
        Download-FileReliable -Url "https://go.microsoft.com/fwlink/p/?LinkId=2124703" -OutFile $Bootstrap
        Start-Process -FilePath $Bootstrap -ArgumentList "/silent", "/install" -Wait
    } catch {
        Write-Host "Could not auto-install WebView2 Runtime. Install it from https://developer.microsoft.com/en-us/microsoft-edge/webview2/ if Nimble does not open." -ForegroundColor Yellow
    } finally {
        if (Test-Path $Bootstrap) { Remove-Item -Path $Bootstrap -Force -ErrorAction SilentlyContinue }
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

function Register-BrowserAssociations {
    param([string]$TargetExe)
    try {
        $Base = "HKCU:\Software\Clients\StartMenuInternet\Nimble"
        New-Item -Path "$Base\DefaultIcon" -Force | Out-Null
        New-Item -Path "$Base\shell\open\command" -Force | Out-Null
        New-Item -Path "$Base\Capabilities\Startmenu" -Force | Out-Null
        New-Item -Path "$Base\Capabilities\URLAssociations" -Force | Out-Null
        New-Item -Path "$Base\Capabilities\FileAssociations" -Force | Out-Null

        Set-ItemProperty -Path $Base -Name "(default)" -Value "Nimble" -Type String
        Set-ItemProperty -Path "$Base\DefaultIcon" -Name "(default)" -Value "`"$TargetExe`",0" -Type String
        Set-ItemProperty -Path "$Base\shell\open\command" -Name "(default)" -Value "`"$TargetExe`"" -Type String
        Set-ItemProperty -Path "$Base\Capabilities" -Name "ApplicationName" -Value "Nimble" -Type String
        Set-ItemProperty -Path "$Base\Capabilities" -Name "ApplicationDescription" -Value "Nimble - Lightweight personal desktop browser" -Type String
        Set-ItemProperty -Path "$Base\Capabilities" -Name "ApplicationIcon" -Value "`"$TargetExe`",0" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\Startmenu" -Name "StartMenuInternet" -Value "Nimble" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\URLAssociations" -Name "http" -Value "NimbleHTML" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\URLAssociations" -Name "https" -Value "NimbleHTML" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\FileAssociations" -Name ".htm" -Value "NimbleHTML" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\FileAssociations" -Name ".html" -Value "NimbleHTML" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\FileAssociations" -Name ".xhtml" -Value "NimbleHTML" -Type String
        Set-ItemProperty -Path "$Base\Capabilities\FileAssociations" -Name ".pdf" -Value "NimbleHTML" -Type String

        $RegApps = "HKCU:\Software\RegisteredApplications"
        if (-not (Test-Path $RegApps)) { New-Item -Path $RegApps -Force | Out-Null }
        Set-ItemProperty -Path $RegApps -Name "Nimble" -Value "Software\Clients\StartMenuInternet\Nimble\Capabilities" -Type String

        $ProgId = "HKCU:\Software\Classes\NimbleHTML"
        New-Item -Path "$ProgId\DefaultIcon" -Force | Out-Null
        New-Item -Path "$ProgId\shell\open\command" -Force | Out-Null
        Set-ItemProperty -Path $ProgId -Name "(default)" -Value "Nimble HTML Document" -Type String
        Set-ItemProperty -Path "$ProgId\DefaultIcon" -Name "(default)" -Value "`"$TargetExe`",0" -Type String
        Set-ItemProperty -Path "$ProgId\shell\open\command" -Name "(default)" -Value "`"$TargetExe`" `"%1`"" -Type String
    } catch {
        # Best-effort Default Apps registration.
    }
}

function Register-UninstallEntry {
    param([string]$DisplayVersion)
    try {
        # Remove legacy key so Control Panel never shows duplicate rows.
        if (Test-Path $LegacyUninstallRegPath) {
            Remove-Item -Path $LegacyUninstallRegPath -Recurse -Force -ErrorAction SilentlyContinue
        }

        # Do not create a duplicate Control Panel entry if the official NSIS installer
        # is already registered and present on disk.
        if (Test-Path $NsisUninstallRegPath) {
            $NsisUninst = (Get-ItemProperty -Path $NsisUninstallRegPath -Name "UninstallString" -ErrorAction SilentlyContinue).UninstallString
            if ($NsisUninst) {
                $CleanPath = $NsisUninst.Trim()
                if ($CleanPath.StartsWith('"')) {
                    $EndQuote = $CleanPath.IndexOf('"', 1)
                    if ($EndQuote -gt 1) { $CleanPath = $CleanPath.Substring(1, $EndQuote - 1) }
                }
                if ($CleanPath -and (Test-Path $CleanPath)) {
                    return
                }
            }
        }

        if (-not (Test-Path $UninstallRegPath)) {
            New-Item -Path $UninstallRegPath -Force | Out-Null
        }

        $TotalBytes = if (Test-Path $ExePath) { (Get-Item $ExePath).Length } else { 0L }
        $EstimatedKb = [int][Math]::Max(1024, [Math]::Ceiling($TotalBytes / 1024.0))

        Set-ItemProperty -Path $UninstallRegPath -Name "DisplayName" -Value "Nimble" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "DisplayVersion" -Value $DisplayVersion -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "Publisher" -Value "ItzEvhyx" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "DisplayIcon" -Value "`"$ExePath`",0" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "InstallLocation" -Value $InstallDir -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "InstallDate" -Value (Get-Date -Format "yyyyMMdd") -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "URLInfoAbout" -Value "https://github.com/$Repo" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "HelpLink" -Value "https://github.com/$Repo" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "UninstallString" -Value "`"$ExePath`" --uninstall" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "QuietUninstallString" -Value "`"$ExePath`" --uninstall --yes" -Type String
        Set-ItemProperty -Path $UninstallRegPath -Name "EstimatedSize" -Value $EstimatedKb -Type DWord
        Set-ItemProperty -Path $UninstallRegPath -Name "NoModify" -Value 1 -Type DWord
        Set-ItemProperty -Path $UninstallRegPath -Name "NoRepair" -Value 1 -Type DWord
    } catch {
        # Best-effort registry entry.
    }
}

Write-Host "Installing Nimble Browser for Windows..." -ForegroundColor Cyan

if (-not (Test-Path $InstallDir)) {
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
}

$Release = Get-TargetRelease -RequestedVersion $Version
$Tag = if ($Version) { $Version } elseif ($Release -and $Release.tag_name) { $Release.tag_name.ToString().Trim() } else { $FallbackVersion }

$AssetUrl = ""
$ShaUrl = ""
$ExpectedSize = 0
if ($Release -and $Release.assets) {
    $ArchiveAsset = $Release.assets | Where-Object { $_.name -like "nimble-*$AssetTarget.zip" -and $_.name -notlike "*.sha256" } | Select-Object -First 1
    if ($ArchiveAsset) {
        $AssetUrl = $ArchiveAsset.browser_download_url
        if ($ArchiveAsset.size) { $ExpectedSize = [int64]$ArchiveAsset.size }
    }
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
    $ExpectedSha = Get-ExpectedSha256 -ShaUrl $ShaUrl
    $MaxAttempts = 3
    $DownloadVerified = $false
    $LastError = ""

    Write-Host "Downloading Nimble $Tag ($AssetTarget)..."
    for ($Attempt = 1; $Attempt -le $MaxAttempts; $Attempt++) {
        try {
            Download-FileReliable -Url $AssetUrl -OutFile $ZipPath
            $ActualSize = if (Test-Path $ZipPath) { (Get-Item -Path $ZipPath).Length } else { 0 }
            if ($ExpectedSize -gt 0 -and $ActualSize -ne $ExpectedSize) {
                $LastError = "Downloaded archive size mismatch (expected $ExpectedSize bytes, got $ActualSize bytes)."
            } elseif (-not (Test-ZipHeader -FilePath $ZipPath)) {
                $LastError = "Downloaded file is not a valid ZIP archive ($ActualSize bytes)."
            } else {
                $ActualSha = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
                if ($ExpectedSha -and ($ExpectedSha -ne $ActualSha)) {
                    $LastError = "Checksum mismatch! Expected $ExpectedSha, got $ActualSha ($ActualSize bytes)."
                } else {
                    $DownloadVerified = $true
                    break
                }
            }
        } catch {
            $LastError = $_.Exception.Message
        }

        if ($Attempt -lt $MaxAttempts) {
            Write-Host "Download attempt $Attempt failed ($LastError) Retrying..." -ForegroundColor Yellow
            Start-Sleep -Seconds ($Attempt * 2)
        }
    }

    if (-not $DownloadVerified) {
        throw $LastError
    }

    $ExtractDir = Join-Path $TmpDir "extract"
    Expand-Archive -Path $ZipPath -DestinationPath $ExtractDir -Force
    $FoundExe = Get-ChildItem -Path $ExtractDir -Filter "nimble.exe" -Recurse | Select-Object -First 1
    if (-not $FoundExe) {
        throw "nimble.exe not found inside release archive."
    }

    Stop-RunningNimble
    Ensure-WebView2Runtime
    Copy-Item -Path $FoundExe.FullName -Destination $ExePath -Force
    $NsisExePath = Join-Path (Join-Path $env:LOCALAPPDATA "Nimble") "nimble.exe"
    if (Test-Path $NsisExePath) {
        Copy-Item -Path $FoundExe.FullName -Destination $NsisExePath -Force -ErrorAction SilentlyContinue
    }
    Ensure-UserPathContains -Dir $InstallDir
    Create-StartMenuShortcut -TargetExe $ExePath
    Register-BrowserAssociations -TargetExe $ExePath
    Register-UninstallEntry -DisplayVersion ($Tag.TrimStart("v"))

    Write-Host ""
    Write-Host "Nimble $Tag installed to $ExePath" -ForegroundColor Green
    Write-Host "  Uninstall anytime from Windows Settings > Installed apps or Control Panel." -ForegroundColor Gray
    Write-Host ""

    if ((-not $NoLaunch) -and [Environment]::UserInteractive) {
        try {
            Write-Host "Launching Nimble..." -ForegroundColor Cyan
            Start-Process -FilePath $ExePath
        } catch {
            Write-Host "Open a new terminal and run 'nimble' or launch Nimble from Start."
        }
    }
} finally {
    if (Test-Path $TmpDir) {
        Remove-Item -Path $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
