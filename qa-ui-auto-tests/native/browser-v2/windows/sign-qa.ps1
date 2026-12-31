#requires -Version 7.4
# A disposable signing identity for the pinned Windows QA payload only.
# Never import this identity into a certificate store or use it for distribution.
using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates

param(
  [Parameter(Mandatory)][string]$Runtime,
  [ValidatePattern('^[a-fA-F0-9]{64}$')][string]$VerifyPin,
  [switch]$RequireWindowsTrust
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows Authenticode required' }
Add-Type -Path (Join-Path $PSScriptRoot 'Authenticode.cs')
$Runtime = [IO.Path]::GetFullPath($Runtime)
$images = @(
  'taomni_cef_qa.exe', 'taomni_cef_host_qa.exe', 'taomni_cef_qa.dll', 'chrome_elf.dll', 'libcef.dll',
  'dxcompiler.dll', 'vk_swiftshader.dll', 'vulkan-1.dll'
)
$vendor = 'd3dcompiler_47.dll'

function New-DisposableIdentity([RSA]$Key) {
  $subject = "CN=Taomni CEF QA Only $([Guid]::NewGuid().ToString('N'))"
  $request = [CertificateRequest]::new(
    $subject, $Key, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
  $oids = [OidCollection]::new()
  [void]$oids.Add([Oid]::new('1.3.6.1.5.5.7.3.3'))
  $request.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($oids, $true))
  $usage = [X509KeyUsageFlags]::DigitalSignature
  $request.CertificateExtensions.Add([X509KeyUsageExtension]::new($usage, $true))
  $request.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($false, $false, 0, $true))
  $now = [DateTimeOffset]::UtcNow
  return $request.CreateSelfSigned($now.AddMinutes(-2), $now.AddHours(12))
}

function Assert-PinnedImage([string]$Path, [string]$Pin) {
  # Insist on platform trust for live launches. Build-only validation uses
  # the specific untrusted-root status, never a generic PowerShell error.
  $status = [TaomniCefQa.Authenticode]::Verify($Path)
  $expected = if ($RequireWindowsTrust) { '00000000' } else { '800B0109' }
  if ($status -ne $expected) { throw "Unexpected QA Authenticode result $status" }
  $signature = Get-AuthenticodeSignature -LiteralPath $Path
  if ($RequireWindowsTrust -and $signature.Status -ne 'Valid') {
    throw 'Windows rejected the QA image'
  }
  $signer = $signature.SignerCertificate
  if ($signature.SignatureType -ne 'Authenticode' -or !$signer -or
      $signer.Subject -cnotmatch '^CN=Taomni CEF QA Only [a-f0-9]{32}$' -or
      $signer.GetCertHashString([HashAlgorithmName]::SHA256) -ne $Pin) {
    throw 'Unexpected QA code-signing identity'
  }

  $chain = [X509Chain]::new()
  try {
    $chain.ChainPolicy.TrustMode = [X509ChainTrustMode]::CustomRootTrust
    $chain.ChainPolicy.RevocationMode = [X509RevocationMode]::NoCheck
    $chain.ChainPolicy.DisableCertificateDownloads = $true
    [void]$chain.ChainPolicy.ApplicationPolicy.Add([Oid]::new('1.3.6.1.5.5.7.3.3'))
    [void]$chain.ChainPolicy.CustomTrustStore.Add($signer)
    if (!$chain.Build($signer) -or $chain.ChainElements.Count -ne 1) {
      throw 'QA chain is invalid for code signing'
    }
  } finally {
    $chain.Dispose()
  }
}

function Assert-SigningLocation {
  $base = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../../../../qa-ui-auto-report/_local/bv2-cef-qa'))
  $relative = [IO.Path]::GetRelativePath($base, $Runtime)
  if ($relative -cnotmatch '^candidate-[a-f0-9]{16}\\staging\\runtime$') {
    throw 'Will only sign a new isolated QA candidate'
  }
  for ($current = [IO.DirectoryInfo]::new($Runtime); $current; $current = $current.Parent) {
    if ($current.Attributes -band [IO.FileAttributes]::ReparsePoint) {
      throw 'Linked signing directory'
    }
  }
  foreach ($image in $images) {
    $file = Get-Item -LiteralPath (Join-Path $Runtime $image)
    if ($file.PSIsContainer -or $file.LinkType -or
        ($file.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
        [TaomniCefQa.Authenticode]::Verify($file.FullName) -ne '800B0100') {
      throw "Expected an unsigned regular file in staging ($image)"
    }
  }
}

$vendorPath = Join-Path $Runtime $vendor
$existing = Get-AuthenticodeSignature -LiteralPath $vendorPath
if ($existing.Status -ne 'Valid' -or $existing.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,' -or
    [TaomniCefQa.Authenticode]::Verify($vendorPath) -ne '00000000') {
  throw 'Pinned Microsoft image failed verification'
}

if (!$VerifyPin) {
  if ($RequireWindowsTrust) { throw 'Verification requires an independent certificate pin' }
  Assert-SigningLocation
  $rsa = [RSA]::Create(3072)
  $certificate = $null
  try {
    $certificate = New-DisposableIdentity $rsa
    $VerifyPin = $certificate.GetCertHashString([HashAlgorithmName]::SHA256)
    foreach ($image in $images) {
      $path = Join-Path $Runtime $image
      $null = Set-AuthenticodeSignature -LiteralPath $path -Certificate $certificate -HashAlgorithm SHA256
    }
  } finally {
    if ($certificate) { $certificate.Dispose() }
    $rsa.Dispose()
  }
}

foreach ($image in $images) {
  Assert-PinnedImage (Join-Path $Runtime $image) $VerifyPin
}

[ordered]@{
  certificateSha256 = $VerifyPin
  qaImages = $images
  microsoftImage = $vendor
  policy = if ($RequireWindowsTrust) { 'Windows trusted QA' } else { 'QA only, isolated leaf pin, platform trust absent' }
} | ConvertTo-Json -Compress
