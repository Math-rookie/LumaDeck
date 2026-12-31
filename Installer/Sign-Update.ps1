#requires -Version 7.0
using namespace System.Security.Cryptography
using namespace System.IO

# Run on the release machine only. No network, export, key replacement or upload.
# -InitializeKey prints the public key to embed in UpdateFeed.cs BEFORE building.
# -Installer .\LumaDeck-Setup.exe -Version 0.2.7 signs the finished installer.
[CmdletBinding(DefaultParameterSetName = 'Sign', PositionalBinding = $false)]
param(
    [Parameter(Mandatory, ParameterSetName = 'Initialize')]
    [switch]$InitializeKey,
    [Parameter(Mandatory, ParameterSetName = 'Sign')]
    [ValidateNotNullOrEmpty()][string]$Installer,
    [Parameter(Mandatory, ParameterSetName = 'Sign')]
    [ValidateNotNullOrEmpty()][string]$Version
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'This tool requires Windows CNG.' }
$name = 'LumaDeck.Release.v1'
$provider = [CngProvider]::MicrosoftSoftwareKeyStorageProvider
$alg = [CngAlgorithm]::ECDsaP256
$key = $signer = $inputFile = $null
try {
    if ($PSCmdlet.ParameterSetName -eq 'Sign') {
        if ($Version -cnotmatch '\A(?:0|[1-9][0-9]{0,4})(?:\.(?:0|[1-9][0-9]{0,4})){2}\z') {
            throw 'Expected a three-part decimal version without leading zeros.'
        }
        foreach ($part in $Version.Split('.')) {
            if ([int]$part -gt 65535) { throw 'Version component exceeds 65535.' }
        }
        # Resolve a local path without parsing URLs, provider syntax or wildcard patterns.
        $path = [Path]::GetFullPath($Installer, $PWD.ProviderPath)
        if ($path -cnotmatch '\A[A-Za-z]:\\[^:]+\.exe\z' -or
            [DriveInfo]::new([Path]::GetPathRoot($path)).DriveType -ne [DriveType]::Fixed) {
            throw 'Specify a local Windows installer path.'
        }
        $file = [FileInfo]::new($path)
        for ($node = $file.Directory; $node; $node = $node.Parent) {
            if ($node.Attributes -band [FileAttributes]::ReparsePoint) { throw 'Linked directory rejected.' }
        }
        if (!$file.Exists -or ($file.Attributes -band [FileAttributes]::ReparsePoint)) {
            throw 'Installer not found or linked file.'
        }
        $outputPath = [Path]::Combine($file.DirectoryName, 'LumaDeck-update.json')
        if ([File]::Exists($outputPath)) { throw 'An update manifest already exists. Use a fresh release directory.' }
        # Deny writes and replacement from PE validation through manifest creation.
        $inputFile = [File]::Open($path, [FileMode]::Open, [FileAccess]::Read, [FileShare]::Read)
        $size = $inputFile.Length
        if ($size -lt 1 -or $size -gt 268435456) { throw 'Unexpected installer size.' }
        $info = [Diagnostics.FileVersionInfo]::GetVersionInfo($path)
        # Inno Setup pads its version resources with trailing spaces.
        if ($info.ProductName.TrimEnd(' ') -cne 'LumaDeck' -or $info.FileVersion.TrimEnd(' ') -cne "$Version.0") {
            throw 'Wrong installer product name or file version.'
        }
        $source = [File]::ReadAllText([Path]::Combine($PSScriptRoot, '..\Island\src\BrimDeck\UpdateFeed.cs'))
        $pins = [regex]::Matches($source, '(?m)^\s*internal const string PublicKey = "([A-Za-z0-9+/=]+)";')
        if ($pins.Count -ne 1) { throw 'Could not identify a unique UpdateFeed public key.' }
    }

    if ([CngKey]::Exists($name, $provider)) {
        $key = [CngKey]::Open($name, $provider)
    } elseif ($InitializeKey) {
        $options = [CngKeyCreationParameters]::new()
        $options.Provider = $provider
        $options.KeyCreationOptions = [CngKeyCreationOptions]::None
        $options.KeyUsage = [CngKeyUsages]::Signing
        $options.ExportPolicy = [CngExportPolicies]::None
        $key = [CngKey]::Create($alg, $name, $options)
    } else {
        throw 'Release signing key missing. Use the original Windows release account.'
    }
    if ($key.Algorithm.Algorithm -cne $alg.Algorithm -or $key.IsMachineKey -or $key.IsEphemeral -or
        $key.ExportPolicy -ne [CngExportPolicies]::None -or $key.KeyUsage -ne [CngKeyUsages]::Signing) {
        throw 'Unexpected key type or policy.'
    }
    $signer = [ECDsaCng]::new($key)
    $publicKey = [Convert]::ToBase64String($signer.ExportSubjectPublicKeyInfo())
    if ($PSCmdlet.ParameterSetName -eq 'Initialize') {
        $publicKey
        return
    }
    if ($publicKey -cne $pins[0].Groups[1].Value) { throw 'Release key does not match the pinned public key.' }
    $hash = [SHA256]::Create()
    try { $digest = [BitConverter]::ToString($hash.ComputeHash($inputFile)).Replace('-', '') }
    finally { $hash.Dispose() }
    $content = @('LumaDeck', 'win-x64', $Version, $size.ToString([Globalization.CultureInfo]::InvariantCulture), $digest, '') -join [char]10
    $bytes = [Text.Encoding]::UTF8.GetBytes($content)
    # ECDsaCng's two-argument SignData uses fixed-width IEEE P1363.
    $signature = $signer.SignData($bytes, [HashAlgorithmName]::SHA256)
    if ($signature.Length -ne 64 -or !$signer.VerifyData($bytes, $signature, [HashAlgorithmName]::SHA256)) {
        throw 'Update signature verification failed.'
    }
    $json = [ordered]@{
        version = $Version
        size = $size
        sha256 = $digest
        signature = [Convert]::ToBase64String($signature)
    } | ConvertTo-Json -Compress
    $encoded = [Text.Encoding]::UTF8.GetBytes($json)
    $outputFile = [File]::Open($outputPath, [FileMode]::CreateNew, [FileAccess]::Write, [FileShare]::None)
    try { $outputFile.Write($encoded, 0, $encoded.Length) }
    finally { $outputFile.Dispose() }
    $outputPath
}
finally {
    if ($signer) { $signer.Dispose() }
    if ($key) { $key.Dispose() }
    if ($inputFile) { $inputFile.Dispose() }
}
