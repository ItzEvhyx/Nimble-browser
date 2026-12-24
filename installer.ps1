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
    $TlsProtocols = [Net.SecurityProtocolType]::Tls12
    if ([Enum]::GetNames([Net.SecurityProtocolType]) -contains "Tls13") {
        $TlsProtocols = $TlsProtocols -bor [Net.SecurityProtocolType]::Tls13
    }
    [Net.ServicePointManager]::SecurityProtocol = $TlsProtocols
} catch {
    # Ignore when SecurityProtocol is managed by the runtime.
}

$Repo = "ItzEvhyx/Nimble-browser"
# Provisioned updater minisign public key from src-tauri/tauri.conf.json.
$MinisignPubkey = "RWRNTjtudI8CnfZR69FTrWf7+/RykQCrKtTmyt9LBxcU+kbMCMSiq+PR"
$InstallDir = Join-Path $env:USERPROFILE ".local\bin"
$ExePath = Join-Path $InstallDir "nimble.exe"
$AssetTarget = "x86_64-pc-windows-msvc"
$UninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble-Local"
$LegacyUninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\NimbleBrowser"
$NsisUninstallRegPath = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble"
$StartMenuShortcut = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Nimble.lnk"

function Assert-ValidRepo {
    param([string]$RepoName)
    if ([string]::IsNullOrWhiteSpace($RepoName) -or ($RepoName -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$') -or ($RepoName -like '*..*')) {
        throw "Invalid repository identifier: '$RepoName'."
    }
}

function Assert-ValidVersionTag {
    param([string]$TagValue)
    if ([string]::IsNullOrWhiteSpace($TagValue) -or ($TagValue -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z][0-9A-Za-z.-]*)?$') -or ($TagValue -like '*..*')) {
        throw "Invalid release version tag: '$TagValue' (expected format like v1.1.4)."
    }
}

function Assert-TrustedHttpsUrl {
    param(
        [string]$Url,
        [string]$RequiredPrefix = ""
    )
    if ([string]::IsNullOrWhiteSpace($Url)) {
        throw "Refusing empty URL."
    }
    if ($Url -match '\s' -or $Url -like '*..*') {
        throw "Refusing malformed URL: $Url"
    }
    $Parsed = $null
    if (-not [System.Uri]::TryCreate($Url, [System.UriKind]::Absolute, [ref]$Parsed)) {
        throw "Refusing unparseable URL: $Url"
    }
    if ($Parsed.Scheme -ne "https") {
        throw "Refusing non-HTTPS URL: $Url"
    }
    if (-not [string]::IsNullOrEmpty($Parsed.UserInfo)) {
        throw "Refusing URL containing credentials: $Url"
    }
    if ($RequiredPrefix -and (-not $Url.StartsWith($RequiredPrefix, [System.StringComparison]::Ordinal))) {
        throw "Refusing untrusted URL outside ${RequiredPrefix}: $Url"
    }
    return $Parsed
}

function Invoke-SecureHttpsRequest {
    param(
        [string]$Url,
        [string]$RequiredPrefix = "",
        [string]$OutFile = "",
        [int]$MaxRedirects = 5
    )
    $CurrentUri = Assert-TrustedHttpsUrl -Url $Url -RequiredPrefix $RequiredPrefix
    for ($Hop = 0; $Hop -le $MaxRedirects; $Hop++) {
        $Req = [System.Net.HttpWebRequest]::Create($CurrentUri)
        $Req.Method = "GET"
        $Req.AllowAutoRedirect = $false
        $Req.UserAgent = "nimble-installer"
        $Req.Timeout = 30000
        $Req.ReadWriteTimeout = 60000

        $Resp = $null
        try {
            $Resp = [System.Net.HttpWebResponse]$Req.GetResponse()
            $Code = [int]$Resp.StatusCode
            if ($Code -eq 301 -or $Code -eq 302 -or $Code -eq 303 -or $Code -eq 307 -or $Code -eq 308) {
                $Location = $Resp.Headers["Location"]
                if ([string]::IsNullOrWhiteSpace($Location)) {
                    throw "Redirect response from $($CurrentUri.AbsoluteUri) missing Location header."
                }
                if ($Hop -eq $MaxRedirects) {
                    throw "Too many HTTPS redirects (limit: $MaxRedirects)."
                }
                $NextUri = New-Object System.Uri($CurrentUri, $Location)
                if ($NextUri.Scheme -ne "https") {
                    throw "Refusing redirect leaving HTTPS: $($NextUri.AbsoluteUri)"
                }
                if (-not [string]::IsNullOrEmpty($NextUri.UserInfo)) {
                    throw "Refusing redirect URL containing credentials: $($NextUri.AbsoluteUri)"
                }
                $CurrentUri = $NextUri
                continue
            }
            if ($Code -lt 200 -or $Code -ge 300) {
                throw "HTTPS request failed with HTTP status $Code for $($CurrentUri.AbsoluteUri)."
            }
            $Stream = $Resp.GetResponseStream()
            if ($OutFile) {
                $Fs = [System.IO.File]::Create($OutFile)
                try {
                    $Stream.CopyTo($Fs)
                } finally {
                    $Fs.Dispose()
                }
                return $CurrentUri.AbsoluteUri
            } else {
                $Reader = New-Object System.IO.StreamReader($Stream, [System.Text.Encoding]::UTF8)
                try {
                    return $Reader.ReadToEnd()
                } finally {
                    $Reader.Dispose()
                }
            }
        } finally {
            if ($Resp) { $Resp.Dispose() }
        }
    }
    throw "HTTPS request exceeded redirect limit."
}

function Parse-Sha256Checksum {
    param(
        [string]$Content,
        [string]$ExpectedFileName = ""
    )
    if ([string]::IsNullOrWhiteSpace($Content)) {
        throw "SHA-256 checksum content is empty."
    }
    $Lines = @($Content -split "`r?`n" | Where-Object { -not [string]::IsNullOrWhiteSpace($_) })
    if ($Lines.Count -ne 1) {
        throw "Malformed SHA-256 checksum file (expected 1 entry, found $($Lines.Count))."
    }
    $Tokens = @($Lines[0].Trim() -split '\s+')
    if ($Tokens.Count -lt 1 -or $Tokens.Count -gt 2) {
        throw "Malformed SHA-256 checksum line: unexpected token count."
    }
    $Hash = $Tokens[0].ToLowerInvariant()
    if ($Hash -notmatch '^[0-9a-f]{64}$') {
        throw "Malformed SHA-256 checksum value: '$Hash'."
    }
    if ($Tokens.Count -eq 2 -and $ExpectedFileName) {
        $Listed = $Tokens[1]
        if ($Listed.StartsWith("*")) { $Listed = $Listed.Substring(1) }
        if ($Listed.StartsWith("./")) { $Listed = $Listed.Substring(2) }
        if ($Listed -ne $ExpectedFileName) {
            throw "SHA-256 checksum file is for '$Listed', expected '$ExpectedFileName'."
        }
    }
    return $Hash
}

function Get-FileSha256Hex {
    param([string]$FilePath)
    if (-not (Get-Command "Get-FileHash" -ErrorAction SilentlyContinue)) {
        throw "Required verification cmdlet 'Get-FileHash' is not available."
    }
    if (-not (Test-Path -LiteralPath $FilePath)) {
        throw "Cannot hash missing file: $FilePath"
    }
    $Digest = (Get-FileHash -LiteralPath $FilePath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($Digest -notmatch '^[0-9a-f]{64}$') {
        throw "Failed to compute valid SHA-256 digest for $FilePath."
    }
    return $Digest
}

function Test-ZipHeader {
    param([string]$FilePath)
    if (-not (Test-Path -LiteralPath $FilePath)) { return $false }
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

function Test-PeHeader {
    param([string]$FilePath)
    if (-not (Test-Path -LiteralPath $FilePath)) { return $false }
    $Stream = $null
    try {
        $Stream = [System.IO.File]::OpenRead($FilePath)
        if ($Stream.Length -lt 64) { return $false }
        $Buf = New-Object byte[] 2
        $Read = $Stream.Read($Buf, 0, 2)
        return ($Read -eq 2 -and $Buf[0] -eq 0x4D -and $Buf[1] -eq 0x5A)
    } catch {
        return $false
    } finally {
        if ($Stream) { $Stream.Dispose() }
    }
}

function Test-ZipArchiveSafety {
    param(
        [string]$ZipPath,
        [string]$DestinationDir,
        [string]$RequiredLeafFile = "nimble.exe"
    )
    if (-not (Test-ZipHeader -FilePath $ZipPath)) {
        throw "Downloaded file is not a valid ZIP archive."
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $DestFull = [System.IO.Path]::GetFullPath($DestinationDir)
    $Sep = [System.IO.Path]::DirectorySeparatorChar.ToString()
    $DestPrefix = if ($DestFull.EndsWith($Sep)) { $DestFull } else { $DestFull + $Sep }

    $Zip = $null
    $FoundRequired = $false
    try {
        $Zip = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
        if ($Zip.Entries.Count -eq 0) {
            throw "Refusing empty ZIP archive."
        }
        foreach ($Entry in $Zip.Entries) {
            $Name = $Entry.FullName
            if ([string]::IsNullOrWhiteSpace($Name)) {
                throw "Refusing ZIP archive with empty entry name."
            }
            if ($Name.StartsWith("/") -or $Name.StartsWith("\") -or ($Name -match '^[A-Za-z]:')) {
                throw "Refusing ZIP archive with rooted path entry: $Name"
            }
            $Segments = $Name -split '[/\\]'
            foreach ($Seg in $Segments) {
                if ($Seg -eq "..") {
                    throw "Refusing ZIP archive with path traversal entry: $Name"
                }
            }
            $Resolved = [System.IO.Path]::GetFullPath((Join-Path $DestFull $Name))
            if (-not $Resolved.StartsWith($DestPrefix, [System.StringComparison]::OrdinalIgnoreCase)) {
                throw "Refusing ZIP archive entry resolving outside staging directory: $Name"
            }
            if ($RequiredLeafFile -and (-not $Name.EndsWith("/")) -and (-not $Name.EndsWith("\"))) {
                $Leaf = $Segments[$Segments.Length - 1]
                if ($Leaf.Equals($RequiredLeafFile, [System.StringComparison]::OrdinalIgnoreCase)) {
                    $FoundRequired = $true
                }
            }
        }
    } finally {
        if ($Zip) { $Zip.Dispose() }
    }
    if ($RequiredLeafFile -and (-not $FoundRequired)) {
        throw "$RequiredLeafFile not found inside release archive."
    }
}

function Assert-AuthenticodeValid {
    param(
        [string]$FilePath,
        [string]$RequiredSubjectPattern = ""
    )
    if (-not (Get-Command "Get-AuthenticodeSignature" -ErrorAction SilentlyContinue)) {
        throw "Required verification cmdlet 'Get-AuthenticodeSignature' is not available."
    }
    if (-not (Test-Path -LiteralPath $FilePath)) {
        throw "Cannot verify Authenticode signature of missing file: $FilePath"
    }
    $Sig = Get-AuthenticodeSignature -FilePath $FilePath
    if (-not $Sig -or $Sig.Status -ne "Valid" -or (-not $Sig.SignerCertificate)) {
        $StatusText = if ($Sig) { "$($Sig.Status) ($($Sig.StatusMessage))" } else { "unavailable" }
        throw "Authenticode signature verification failed for $(Split-Path -Leaf $FilePath): $StatusText. Refusing to execute or install."
    }
    if ($RequiredSubjectPattern -and ($Sig.SignerCertificate.Subject -notmatch $RequiredSubjectPattern)) {
        throw "Authenticode signer '$($Sig.SignerCertificate.Subject)' does not match expected publisher."
    }
}

function Assert-BinaryVersionMatchesTag {
    param(
        [string]$ProductVersion,
        [string]$ExpectedTag
    )
    if ([string]::IsNullOrWhiteSpace($ProductVersion)) {
        return
    }
    $ExpectedBase = ($ExpectedTag.TrimStart("v") -split '-')[0]
    $ActualBase = ($ProductVersion.Trim().TrimStart("v") -split '[+\s-]')[0]
    if (($ActualBase -ne $ExpectedBase) -and ($ActualBase -ne "$ExpectedBase.0")) {
        throw "Binary version '$ProductVersion' does not match release tag '$ExpectedTag'."
    }
}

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
    $ApiPrefix = "https://api.github.com/repos/$Repo/releases"
    if ($RequestedVersion) {
        try {
            $Json = Invoke-SecureHttpsRequest -Url "$ApiPrefix/tags/$RequestedVersion" -RequiredPrefix "$ApiPrefix/"
            return ($Json | ConvertFrom-Json)
        } catch {
            return $null
        }
    }
    try {
        $LatestJson = Invoke-SecureHttpsRequest -Url "$ApiPrefix/latest" -RequiredPrefix "$ApiPrefix/"
        $Latest = $LatestJson | ConvertFrom-Json
        if ($Latest -and $Latest.assets) { return $Latest }
    } catch {
        # The releases list also includes prereleases.
    }
    try {
        $ListJson = Invoke-SecureHttpsRequest -Url "$ApiPrefix?per_page=1" -RequiredPrefix $ApiPrefix
        $List = $ListJson | ConvertFrom-Json
        if ($List -and $List.Count -gt 0) { return $List[0] }
    } catch {
        return $null
    }
    return $null
}

function Get-ExpectedSha256 {
    param(
        [string]$ShaUrl,
        [string]$RequiredPrefix,
        [string]$ExpectedFileName
    )
    if ([string]::IsNullOrWhiteSpace($ShaUrl)) {
        throw "Missing SHA-256 checksum URL for $ExpectedFileName."
    }
    $ShaText = Invoke-SecureHttpsRequest -Url $ShaUrl -RequiredPrefix $RequiredPrefix
    return (Parse-Sha256Checksum -Content $ShaText -ExpectedFileName $ExpectedFileName)
}

function Resolve-ReleaseAssetUrls {
    param(
        $Release,
        [string]$Tag,
        [string]$AssetTarget,
        [string]$RepoName
    )
    Assert-ValidRepo -RepoName $RepoName
    Assert-ValidVersionTag -TagValue $Tag

    $ExpectedArchiveName = "nimble-$Tag-$AssetTarget.zip"
    $ExpectedShaName = "$ExpectedArchiveName.sha256"
    $ExpectedSigName = "$ExpectedArchiveName.sig"
    $ReleaseBaseUrl = "https://github.com/$RepoName/releases/download/$Tag/"

    $AssetUrl = ""
    $ShaUrl = ""
    $SigUrl = ""
    $ExpectedSize = 0L

    if ($null -ne $Release) {
        $Assets = @($Release.assets)
        $ArchiveAsset = $Assets | Where-Object { $_.name -ceq $ExpectedArchiveName } | Select-Object -First 1
        if (-not $ArchiveAsset) {
            throw "Release $Tag does not provide expected asset $ExpectedArchiveName."
        }
        $AssetUrl = $ArchiveAsset.browser_download_url
        if ($ArchiveAsset.size) { $ExpectedSize = [int64]$ArchiveAsset.size }

        $ShaAsset = $Assets | Where-Object { $_.name -ceq $ExpectedShaName } | Select-Object -First 1
        if (-not $ShaAsset) {
            throw "Release $Tag is missing required checksum asset $ExpectedShaName."
        }
        $ShaUrl = $ShaAsset.browser_download_url

        $SigAsset = $Assets | Where-Object { $_.name -ceq $ExpectedSigName } | Select-Object -First 1
        if (-not $SigAsset) {
            throw "Release $Tag is missing required signature asset $ExpectedSigName. Legacy unsigned archives are not supported."
        }
        $SigUrl = $SigAsset.browser_download_url
    } else {
        $AssetUrl = "$ReleaseBaseUrl$ExpectedArchiveName"
        $ShaUrl = "$ReleaseBaseUrl$ExpectedShaName"
        $SigUrl = "$ReleaseBaseUrl$ExpectedSigName"
    }

    Assert-TrustedHttpsUrl -Url $AssetUrl -RequiredPrefix $ReleaseBaseUrl | Out-Null
    Assert-TrustedHttpsUrl -Url $ShaUrl -RequiredPrefix $ReleaseBaseUrl | Out-Null
    Assert-TrustedHttpsUrl -Url $SigUrl -RequiredPrefix $ReleaseBaseUrl | Out-Null

    return [pscustomobject]@{
        ExpectedArchiveName = $ExpectedArchiveName
        ExpectedShaName = $ExpectedShaName
        ExpectedSigName = $ExpectedSigName
        ReleaseBaseUrl = $ReleaseBaseUrl
        AssetUrl = $AssetUrl
        ShaUrl = $ShaUrl
        SigUrl = $SigUrl
        ExpectedSize = $ExpectedSize
    }
}

function Assert-MinisignSignatureValid {
    param(
        [string]$FilePath,
        [string]$SigUrl,
        [string]$RequiredPrefix,
        [string]$ExpectedTag,
        [string]$WorkDir,
        [string]$Pubkey = $MinisignPubkey
    )
    if ([string]::IsNullOrWhiteSpace($FilePath) -or (-not (Test-Path -LiteralPath $FilePath))) {
        throw "Cannot verify signature of missing archive: $FilePath"
    }
    if ((Get-Item -LiteralPath $FilePath).Length -le 0) {
        throw "Cannot verify signature of empty archive: $FilePath"
    }
    if ([string]::IsNullOrWhiteSpace($SigUrl)) {
        throw "Missing required minisign signature URL for $(Split-Path -Leaf $FilePath). Legacy unsigned archives are not supported."
    }
    if ([string]::IsNullOrWhiteSpace($Pubkey)) {
        throw "Provisioned minisign public key is missing."
    }
    Assert-ValidVersionTag -TagValue $ExpectedTag
    $ExpectedVersion = $ExpectedTag.Substring(1)

    $MinisignCmd = Get-Command "minisign" -ErrorAction SilentlyContinue
    if (-not $MinisignCmd) {
        throw "Required verification tool 'minisign' is not installed; cannot verify archive signature."
    }

    $RawSig = Invoke-SecureHttpsRequest -Url $SigUrl -RequiredPrefix $RequiredPrefix
    if ([string]::IsNullOrWhiteSpace($RawSig)) {
        throw "Downloaded minisign signature file from $SigUrl is empty."
    }

    $DecodedText = ""
    if ($RawSig.TrimStart().StartsWith("untrusted comment:", [System.StringComparison]::Ordinal)) {
        $DecodedText = $RawSig
    } else {
        $CompactB64 = ($RawSig -replace '\s+', '')
        if ([string]::IsNullOrWhiteSpace($CompactB64) -or ($CompactB64 -notmatch '^[A-Za-z0-9+/]+=*$')) {
            throw "Malformed published minisign signature file."
        }
        try {
            $DecodedBytes = [System.Convert]::FromBase64String($CompactB64)
        } catch {
            throw "Malformed base64 in published minisign signature file."
        }
        $DecodedText = [System.Text.Encoding]::UTF8.GetString($DecodedBytes)
    }

    $Normalized = ($DecodedText -replace "`r`n", "`n") -replace "`r", "`n"
    if ($Normalized.EndsWith("`n")) {
        $Normalized = $Normalized.Substring(0, $Normalized.Length - 1)
    }
    $Lines = @($Normalized -split "`n")
    if ($Lines.Count -ne 4) {
        throw "Malformed minisign signature: expected 4 lines, found $($Lines.Count)."
    }
    if (-not $Lines[0].StartsWith("untrusted comment:", [System.StringComparison]::Ordinal)) {
        throw "Malformed minisign signature: missing untrusted comment header."
    }
    if ($Lines[1] -notmatch '^[A-Za-z0-9+/]+=*$') {
        throw "Malformed minisign signature: invalid signature payload line."
    }
    if (-not $Lines[2].StartsWith("trusted comment: ", [System.StringComparison]::Ordinal)) {
        throw "Malformed minisign signature: missing trusted comment header."
    }
    if ($Lines[3] -notmatch '^[A-Za-z0-9+/]+=*$') {
        throw "Malformed minisign signature: invalid global signature line."
    }

    $SigFile = Join-Path $WorkDir "archive.sig"
    $CanonicalSig = ($Lines -join "`n") + "`n"
    $Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($SigFile, $CanonicalSig, $Utf8NoBom)

    $global:LASTEXITCODE = 0
    $VerifyOutput = @()
    try {
        $VerifyOutput = @(& $MinisignCmd -Vm $FilePath -P $Pubkey -x $SigFile)
    } catch {
        throw "Minisign signature verification failed for $(Split-Path -Leaf $FilePath): $($_.Exception.Message)"
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Minisign signature verification failed for $(Split-Path -Leaf $FilePath)."
    }

    $TrustedComment = $Lines[2].Substring("trusted comment: ".Length)
    foreach ($OutLine in $VerifyOutput) {
        $TextLine = if ($null -ne $OutLine) { $OutLine.ToString().TrimEnd("`r") } else { "" }
        if ($TextLine.StartsWith("Trusted comment: ", [System.StringComparison]::Ordinal)) {
            $ReportedComment = $TextLine.Substring("Trusted comment: ".Length)
            if ($ReportedComment -cne $TrustedComment) {
                throw "Minisign reported trusted comment does not match signature file."
            }
            break
        }
    }

    $VersionMatches = @()
    foreach ($Field in ($TrustedComment -split "`t")) {
        if ($Field.StartsWith("version:", [System.StringComparison]::Ordinal)) {
            $VersionMatches += $Field.Substring("version:".Length)
        }
    }
    if ($VersionMatches.Count -eq 0 -or [string]::IsNullOrEmpty($VersionMatches[0])) {
        throw "Minisign trusted comment is missing required 'version:$ExpectedVersion' field."
    }
    if ($VersionMatches.Count -gt 1) {
        throw "Minisign trusted comment contains duplicate 'version:' fields."
    }
    if ($VersionMatches[0] -cne $ExpectedVersion) {
        throw "Minisign trusted comment version '$($VersionMatches[0])' does not match requested release tag '$ExpectedTag'."
    }
}

function Download-FileReliable {
    param(
        [string]$Url,
        [string]$RequiredPrefix,
        [string]$OutFile
    )
    Assert-TrustedHttpsUrl -Url $Url -RequiredPrefix $RequiredPrefix | Out-Null
    if (Test-Path -LiteralPath $OutFile) {
        Remove-Item -LiteralPath $OutFile -Force -ErrorAction SilentlyContinue
    }
    $CurlCmd = Get-Command "curl.exe" -ErrorAction SilentlyContinue
    if ($CurlCmd) {
        $Effective = & $CurlCmd.Source --proto =https --proto-redir =https --tlsv1.2 --max-redirs 5 --connect-timeout 15 -fsSL --retry 3 --retry-delay 2 -A "nimble-installer" -o $OutFile -w "%{url_effective}" $Url
        if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $OutFile)) {
            if ([string]::IsNullOrWhiteSpace($Effective) -or (-not $Effective.StartsWith("https://", [System.StringComparison]::OrdinalIgnoreCase))) {
                Remove-Item -LiteralPath $OutFile -Force -ErrorAction SilentlyContinue
                throw "Refusing download whose redirect left HTTPS: $Effective"
            }
            return
        }
        if (Test-Path -LiteralPath $OutFile) {
            Remove-Item -LiteralPath $OutFile -Force -ErrorAction SilentlyContinue
        }
    }
    Invoke-SecureHttpsRequest -Url $Url -RequiredPrefix $RequiredPrefix -OutFile $OutFile | Out-Null
}

function Ensure-WebView2Runtime {
    param([string]$WorkDir)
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
    $BootstrapUrl = "https://go.microsoft.com/fwlink/p/?LinkId=2124703"
    $Bootstrap = Join-Path $WorkDir "MicrosoftEdgeWebview2Setup.exe"
    try {
        Download-FileReliable -Url $BootstrapUrl -RequiredPrefix "https://go.microsoft.com/" -OutFile $Bootstrap
        Assert-AuthenticodeValid -FilePath $Bootstrap -RequiredSubjectPattern "O=Microsoft Corporation"
        Start-Process -FilePath $Bootstrap -ArgumentList "/silent", "/install" -Wait
    } catch {
        Write-Host "Could not verify/install WebView2 Runtime ($($_.Exception.Message)). Install it from https://developer.microsoft.com/en-us/microsoft-edge/webview2/ if Nimble does not open." -ForegroundColor Yellow
    } finally {
        if (Test-Path -LiteralPath $Bootstrap) { Remove-Item -LiteralPath $Bootstrap -Force -ErrorAction SilentlyContinue }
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

Assert-ValidRepo -RepoName $Repo
if (-not [string]::IsNullOrWhiteSpace($Version)) {
    Assert-ValidVersionTag -TagValue $Version
}
if (-not (Get-Command "Get-FileHash" -ErrorAction SilentlyContinue)) {
    throw "Required verification cmdlet 'Get-FileHash' is not available."
}
if (-not (Get-Command "Get-AuthenticodeSignature" -ErrorAction SilentlyContinue)) {
    throw "Required verification cmdlet 'Get-AuthenticodeSignature' is not available."
}
if (-not (Get-Command "minisign" -ErrorAction SilentlyContinue)) {
    throw "Required verification tool 'minisign' is not installed. Install minisign before running installer.ps1."
}

Write-Host "Installing Nimble Browser for Windows..." -ForegroundColor Cyan

if (-not (Test-Path $InstallDir)) {
    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
}

$Release = Get-TargetRelease -RequestedVersion $Version
$Tag = ""
if ($Release -and $Release.tag_name) {
    $ParsedTag = $Release.tag_name.ToString().Trim()
    Assert-ValidVersionTag -TagValue $ParsedTag
    if ($Version -and ($ParsedTag -cne $Version)) {
        throw "Release metadata tag '$ParsedTag' does not match requested version '$Version'."
    }
    $Tag = $ParsedTag
} elseif ($Version) {
    $Tag = $Version
    $Release = $null
} else {
    throw "Could not resolve latest release tag from GitHub. Retry later or specify -Version vX.Y.Z."
}

$Resolved = Resolve-ReleaseAssetUrls -Release $Release -Tag $Tag -AssetTarget $AssetTarget -RepoName $Repo
$ExpectedArchiveName = $Resolved.ExpectedArchiveName
$ReleaseBaseUrl = $Resolved.ReleaseBaseUrl
$AssetUrl = $Resolved.AssetUrl
$ShaUrl = $Resolved.ShaUrl
$SigUrl = $Resolved.SigUrl
$ExpectedSize = $Resolved.ExpectedSize

$TmpDir = Join-Path $env:TEMP ("nimble-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $TmpDir -Force | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $ExpectedArchiveName
    $ExtractDir = Join-Path $TmpDir "extract"
    $ExpectedSha = Get-ExpectedSha256 -ShaUrl $ShaUrl -RequiredPrefix $ReleaseBaseUrl -ExpectedFileName $ExpectedArchiveName
    $MaxAttempts = 3
    $DownloadVerified = $false
    $LastError = ""

    Write-Host "Downloading Nimble $Tag ($AssetTarget)..."
    for ($Attempt = 1; $Attempt -le $MaxAttempts; $Attempt++) {
        try {
            Download-FileReliable -Url $AssetUrl -RequiredPrefix $ReleaseBaseUrl -OutFile $ZipPath
            $ActualSize = if (Test-Path -LiteralPath $ZipPath) { (Get-Item -LiteralPath $ZipPath).Length } else { 0 }
            if ($ActualSize -le 0) {
                $LastError = "Downloaded archive is empty."
            } elseif ($ExpectedSize -gt 0 -and $ActualSize -ne $ExpectedSize) {
                $LastError = "Downloaded archive size mismatch (expected $ExpectedSize bytes, got $ActualSize bytes)."
            } else {
                $ActualSha = Get-FileSha256Hex -FilePath $ZipPath
                if ($ExpectedSha -ne $ActualSha) {
                    $LastError = "Checksum mismatch! Expected $ExpectedSha, got $ActualSha ($ActualSize bytes)."
                } else {
                    Assert-MinisignSignatureValid -FilePath $ZipPath -SigUrl $SigUrl -RequiredPrefix $ReleaseBaseUrl -ExpectedTag $Tag -WorkDir $TmpDir
                    Test-ZipArchiveSafety -ZipPath $ZipPath -DestinationDir $ExtractDir -RequiredLeafFile "nimble.exe"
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

    New-Item -ItemType Directory -Path $ExtractDir -Force | Out-Null
    Expand-Archive -LiteralPath $ZipPath -DestinationPath $ExtractDir -Force
    $FoundExe = Get-ChildItem -LiteralPath $ExtractDir -Filter "nimble.exe" -File -Recurse | Select-Object -First 1
    if (-not $FoundExe) {
        throw "nimble.exe not found inside release archive."
    }
    if (-not (Test-PeHeader -FilePath $FoundExe.FullName)) {
        throw "Extracted nimble.exe is not a valid Windows PE executable."
    }
    Assert-BinaryVersionMatchesTag -ProductVersion $FoundExe.VersionInfo.ProductVersion -ExpectedTag $Tag
    Assert-AuthenticodeValid -FilePath $FoundExe.FullName

    Stop-RunningNimble
    Ensure-WebView2Runtime -WorkDir $TmpDir
    Copy-Item -LiteralPath $FoundExe.FullName -Destination $ExePath -Force
    $NsisExePath = Join-Path (Join-Path $env:LOCALAPPDATA "Nimble") "nimble.exe"
    if (Test-Path $NsisExePath) {
        Copy-Item -LiteralPath $FoundExe.FullName -Destination $NsisExePath -Force -ErrorAction SilentlyContinue
    }
    Ensure-UserPathContains -Dir $InstallDir
    Create-StartMenuShortcut -TargetExe $ExePath
    Register-BrowserAssociations -TargetExe $ExePath
    Register-UninstallEntry -DisplayVersion ($Tag.TrimStart("v"))

    Write-Host ""
    Write-Host "Nimble $Tag verified (SHA-256 + minisign + Authenticode) and installed to $ExePath" -ForegroundColor Green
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
    if (Test-Path -LiteralPath $TmpDir) {
        Remove-Item -LiteralPath $TmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
