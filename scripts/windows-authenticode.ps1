# Windows Authenticode preflight, signing, and verification helper for Nimble Browser.
# Designed to be invoked by Tauri bundle.windows.signCommand (signing nimble.exe BEFORE
# NSIS/MSI bundling as well as signing final installers) and by post-build verification.
#
# Modes:
#   preflight - Fail closed unless signtool.exe and a complete signing credential set exist.
#   sign      - Sign one or more Windows binaries/installers via Azure Trusted Signing or PFX.
#   verify    - Verify Authenticode signatures and RFC 3161 timestamps (reads NO secrets).
param(
    [Parameter(Mandatory = $true)]
    [ValidateSet("preflight", "sign", "verify")]
    [string]$Mode,

    [string[]]$TargetPath = @(),

    [string]$SignToolPath = "",

    [string]$ExpectedThumbprint = "",

    [string]$ExpectedSubject = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Resolve-SignTool {
    param([string]$OverridePath)
    if (-not [string]::IsNullOrWhiteSpace($OverridePath)) {
        if (-not (Test-Path -LiteralPath $OverridePath -PathType Leaf)) {
            throw "Configured SignToolPath does not exist: $OverridePath"
        }
        return $OverridePath
    }

    $OnPath = Get-Command "signtool.exe" -ErrorAction SilentlyContinue
    if ($OnPath -and $OnPath.Source) {
        return $OnPath.Source
    }

    $KitRoot = "C:\Program Files (x86)\Windows Kits\10\bin"
    if (Test-Path -LiteralPath $KitRoot -PathType Container) {
        $Found = Get-ChildItem -Path $KitRoot -Filter "signtool.exe" -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\signtool\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($Found) {
            return $Found.FullName
        }
    }

    throw "signtool.exe not found. Windows SDK signing tools are required; see docs/signing.md."
}

function Get-SigningProvider {
    $AzureVars = @(
        "AZURE_TRUSTED_SIGNING_ENDPOINT",
        "AZURE_TRUSTED_SIGNING_ACCOUNT",
        "AZURE_TRUSTED_SIGNING_PROFILE",
        "AZURE_CLIENT_ID",
        "AZURE_TENANT_ID",
        "AZURE_CLIENT_SECRET"
    )
    $PfxVars = @(
        "WINDOWS_CERT_BASE64",
        "WINDOWS_CERT_PASSWORD"
    )

    $PresentAzure = @($AzureVars | Where-Object { -not [string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($_)) })
    $PresentPfx = @($PfxVars | Where-Object { -not [string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($_)) })

    if ($PresentAzure.Count -eq $AzureVars.Count) {
        $Dlib = [Environment]::GetEnvironmentVariable("AZURE_SIGNING_DLIB")
        if ([string]::IsNullOrWhiteSpace($Dlib) -or -not (Test-Path -LiteralPath $Dlib -PathType Leaf)) {
            throw "Azure Trusted Signing secrets are configured, but AZURE_SIGNING_DLIB does not point to Azure.CodeSigning.Dlib.dll. See docs/signing.md."
        }
        return "azure"
    }

    if ($PresentAzure.Count -gt 0 -and $PresentAzure.Count -lt $AzureVars.Count) {
        $Missing = @($AzureVars | Where-Object { $PresentAzure -notcontains $_ })
        throw "Incomplete Azure Trusted Signing configuration; missing: $($Missing -join ', '). See docs/signing.md."
    }

    if ($PresentPfx.Count -eq $PfxVars.Count) {
        return "pfx"
    }

    if ($PresentPfx.Count -gt 0 -and $PresentPfx.Count -lt $PfxVars.Count) {
        $Missing = @($PfxVars | Where-Object { $PresentPfx -notcontains $_ })
        throw "Incomplete Windows Authenticode PFX configuration; missing: $($Missing -join ', '). See docs/signing.md."
    }

    throw "No Windows Authenticode signing credentials configured in release-production environment. Configure Azure Trusted Signing (AZURE_TRUSTED_SIGNING_ENDPOINT, AZURE_TRUSTED_SIGNING_ACCOUNT, AZURE_TRUSTED_SIGNING_PROFILE, AZURE_CLIENT_ID, AZURE_TENANT_ID, AZURE_CLIENT_SECRET) or PFX (WINDOWS_CERT_BASE64, WINDOWS_CERT_PASSWORD). See docs/signing.md."
}

function Invoke-AuthenticodeSign {
    param(
        [string]$SignTool,
        [string]$Provider,
        [string[]]$Files
    )
    if ($Files.Count -eq 0) {
        throw "Mode 'sign' requires at least one -TargetPath."
    }
    foreach ($File in $Files) {
        if (-not (Test-Path -LiteralPath $File -PathType Leaf)) {
            throw "Target file to sign does not exist: $File"
        }
    }

    $TempDir = if (-not [string]::IsNullOrWhiteSpace($env:RUNNER_TEMP)) {
        $env:RUNNER_TEMP
    } else {
        [IO.Path]::GetTempPath()
    }
    $Nonce = [Guid]::NewGuid().ToString("N")

    if ($Provider -eq "azure") {
        $Dlib = [Environment]::GetEnvironmentVariable("AZURE_SIGNING_DLIB")
        $MetadataPath = Join-Path $TempDir "nimble-azure-signing-$Nonce.json"
        $Metadata = @{
            Endpoint               = [Environment]::GetEnvironmentVariable("AZURE_TRUSTED_SIGNING_ENDPOINT")
            CodeSigningAccountName = [Environment]::GetEnvironmentVariable("AZURE_TRUSTED_SIGNING_ACCOUNT")
            CertificateProfileName = [Environment]::GetEnvironmentVariable("AZURE_TRUSTED_SIGNING_PROFILE")
        }
        try {
            $Metadata | ConvertTo-Json -Compress | Set-Content -LiteralPath $MetadataPath -Encoding utf8NoBOM
            foreach ($File in $Files) {
                Write-Host "Authenticode signing (Azure Trusted Signing): $File"
                & $SignTool sign /v /fd SHA256 /tr "http://timestamp.acs.microsoft.com" /td SHA256 /dlib $Dlib /dmdf $MetadataPath $File
                if ($LASTEXITCODE -ne 0) {
                    throw "signtool.exe (Azure Trusted Signing) failed with exit code $LASTEXITCODE for $File"
                }
            }
        } finally {
            Remove-Item -LiteralPath $MetadataPath -Force -ErrorAction SilentlyContinue
        }
        return
    }

    if ($Provider -eq "pfx") {
        $CertPath = Join-Path $TempDir "nimble-codesign-$Nonce.pfx"
        $RawBytes = [Convert]::FromBase64String([Environment]::GetEnvironmentVariable("WINDOWS_CERT_BASE64"))
        $Password = [Environment]::GetEnvironmentVariable("WINDOWS_CERT_PASSWORD")
        try {
            [IO.File]::WriteAllBytes($CertPath, $RawBytes)
            foreach ($File in $Files) {
                Write-Host "Authenticode signing (PFX): $File"
                & $SignTool sign /v /f $CertPath /p $Password /fd SHA256 /tr "http://timestamp.digicert.com" /td SHA256 /d "Nimble Browser" /du "https://github.com/ItzEvhyx/Nimble-browser" $File
                if ($LASTEXITCODE -ne 0) {
                    throw "signtool.exe (PFX) failed with exit code $LASTEXITCODE for $File"
                }
            }
        } finally {
            Remove-Item -LiteralPath $CertPath -Force -ErrorAction SilentlyContinue
        }
        return
    }

    throw "Unsupported signing provider: $Provider"
}

function Invoke-AuthenticodeVerify {
    param(
        [string]$SignTool,
        [string[]]$Files,
        [string]$Thumbprint,
        [string]$Subject
    )
    if ($Files.Count -eq 0) {
        throw "Mode 'verify' requires at least one -TargetPath."
    }

    $NormalizedThumbprint = if (-not [string]::IsNullOrWhiteSpace($Thumbprint)) {
        ($Thumbprint -replace '\s+', '').ToUpperInvariant()
    } else {
        ""
    }

    foreach ($File in $Files) {
        if (-not (Test-Path -LiteralPath $File -PathType Leaf)) {
            throw "Target file to verify does not exist: $File"
        }

        Write-Host "Verifying Authenticode signature via signtool: $File"
        & $SignTool verify /pa /v $File
        if ($LASTEXITCODE -ne 0) {
            throw "signtool.exe verify /pa failed with exit code $LASTEXITCODE for $File"
        }

        if ($IsWindows -or $env:OS -eq "Windows_NT") {
            if (-not (Get-Command "Get-AuthenticodeSignature" -ErrorAction SilentlyContinue)) {
                throw "Get-AuthenticodeSignature cmdlet is unavailable on Windows; refusing to skip signature verification."
            }
            $Sig = Get-AuthenticodeSignature -FilePath $File
            if ($Sig.Status -ne "Valid") {
                throw "Authenticode signature status for $File is '$($Sig.Status)' ($($Sig.StatusMessage)), expected 'Valid'."
            }
            if (-not $Sig.SignerCertificate) {
                throw "Authenticode signature for $File is missing SignerCertificate."
            }
            if (-not $Sig.TimeStamperCertificate) {
                throw "Authenticode signature for $File is missing an RFC 3161 TimeStamperCertificate."
            }
            if ($NormalizedThumbprint) {
                $ActualThumb = ($Sig.SignerCertificate.Thumbprint -replace '\s+', '').ToUpperInvariant()
                if ($ActualThumb -ne $NormalizedThumbprint) {
                    throw "Authenticode signer thumbprint mismatch for ${File}: got '$ActualThumb', expected '$NormalizedThumbprint'."
                }
            }
            if (-not [string]::IsNullOrWhiteSpace($Subject)) {
                if ($Sig.SignerCertificate.Subject -notlike "*$Subject*") {
                    throw "Authenticode signer subject mismatch for ${File}: got '$($Sig.SignerCertificate.Subject)', expected to match '*$Subject*'."
                }
            }
            Write-Host "Verified Authenticode OK: $File (Subject=$($Sig.SignerCertificate.Subject), Timestamp=$($Sig.TimeStamperCertificate.Subject))"
        }
    }
}

switch ($Mode) {
    "preflight" {
        $SignTool = Resolve-SignTool -OverridePath $SignToolPath
        $Provider = Get-SigningProvider
        Write-Host "Windows Authenticode preflight passed (provider=$Provider, signtool=$SignTool)"
    }
    "sign" {
        $SignTool = Resolve-SignTool -OverridePath $SignToolPath
        $Provider = Get-SigningProvider
        Invoke-AuthenticodeSign -SignTool $SignTool -Provider $Provider -Files $TargetPath
    }
    "verify" {
        $SignTool = Resolve-SignTool -OverridePath $SignToolPath
        Invoke-AuthenticodeVerify -SignTool $SignTool -Files $TargetPath -Thumbprint $ExpectedThumbprint -Subject $ExpectedSubject
    }
}
