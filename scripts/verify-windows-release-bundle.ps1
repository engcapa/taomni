# Inspect the actual installers, not the build directory (where Cargo already
# puts the DLLs). No installed Taomni or user profile is modified.
param(
  [string]$ReleaseDir = (Join-Path $PSScriptRoot "../src-tauri/target/release"),
  [string]$SevenZip = "7z"
)
$ErrorActionPreference = "Stop"
$ReleaseDir = (Resolve-Path -LiteralPath $ReleaseDir).Path
$dlls = @("sherpa-onnx-c-api.dll", "sherpa-onnx-cxx-api.dll", "onnxruntime.dll", "onnxruntime_providers_shared.dll")
$nsis = @(Get-ChildItem -LiteralPath (Join-Path $ReleaseDir "bundle/nsis") -Filter '*-setup.exe')
$msi = @(Get-ChildItem -LiteralPath (Join-Path $ReleaseDir "bundle/msi") -Filter '*.msi')
if ($nsis.Count -ne 1 -or $msi.Count -ne 1) {
  throw "Expected exactly one NSIS and one MSI installer in $ReleaseDir"
}
function Get-WindowsReleaseInput {
  param([Parameter(Mandatory)][string]$Path)
  $item = Get-Item -LiteralPath $Path -Force
  if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "A Windows release input was redirected"
  }
  $original = (Get-FileHash -Algorithm SHA256 -LiteralPath $item.FullName).Hash
  $auth = Get-AuthenticodeSignature -LiteralPath $item.FullName
  $thumbprint = $null
  if ($auth.SignerCertificate) { $thumbprint = $auth.SignerCertificate.Thumbprint.ToUpperInvariant() }
  return @{
    path = $item.FullName
    sha256 = $original.ToLowerInvariant()
    signature = $auth.Status.ToString()
    signerSha1 = $thumbprint
  }
}

$defender = $null
try {
  $protection = Get-MpComputerStatus -ErrorAction Stop
  if (($protection.AMServiceEnabled -is [bool]) -and ($protection.AntivirusEnabled -is [bool]) -and
      ($protection.RealTimeProtectionEnabled -is [bool])) {
    $defender = @{
      service = $protection.AMServiceEnabled
      antivirus = $protection.AntivirusEnabled
      realtime = $protection.RealTimeProtectionEnabled
    }
  }
} catch {
  Write-Warning "Microsoft Defender status was unavailable. Record independent protection evidence."
}
$inventory = @{
  defender = $defender
  staged = @{
    taomni = Get-WindowsReleaseInput (Join-Path $ReleaseDir "taomni.exe")
    "taomni-cli" = Get-WindowsReleaseInput (Join-Path $PSScriptRoot "../src-tauri/binaries/taomni-cli-x86_64-pc-windows-msvc.exe")
  }
  nsis = @{ installer = Get-WindowsReleaseInput $nsis[0].FullName }
  msi = @{ installer = Get-WindowsReleaseInput $msi[0].FullName }
}
$work = Join-Path ([IO.Path]::GetTempPath()) ("taomni-windows-bundle-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
try {
  $nsisDir = Join-Path $work "nsis"
  & $SevenZip x -y "-o$nsisDir" $nsis[0].FullName | Out-Null
  if ($LASTEXITCODE -ne 0) { throw "Unable to extract NSIS installer" }
  # Administrative extraction lays out the MSI payload without installing it
  # or registering it as the user's app. It also resolves WiX's cabinet IDs.
  $msiDir = Join-Path $work "msi"
  $process = Start-Process msiexec.exe -ArgumentList @('/a', "`"$($msi[0].FullName)`"", '/qn', "TARGETDIR=`"$msiDir`"", '/L*v', "`"$(Join-Path $work 'msi.log')`"") -WindowStyle Hidden -Wait -PassThru
  if ($process.ExitCode -ne 0) {
    Get-Content -LiteralPath (Join-Path $work 'msi.log') -Tail 60
    throw "MSI extraction failed: $($process.ExitCode)"
  }
  $cliHash = $null
  foreach ($directory in @($nsisDir, $msiDir)) {
    $entries = @(Get-ChildItem -LiteralPath $directory -Recurse -Force)
    if ($entries | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint }) {
      throw "The Windows installer contains redirected entries"
    }
    $executables = @($entries | Where-Object { !$_.PSIsContainer -and $_.Name -eq "taomni.exe" })
    if ($executables.Count -ne 1) { throw "Expected one taomni.exe in $directory" }
    $companion = Join-Path $executables[0].DirectoryName "taomni-cli.exe"
    if (!(Test-Path -LiteralPath $companion -PathType Leaf)) { throw "Missing companion CLI next to taomni.exe" }
    $siblings = @($entries | Where-Object { $_.Name -eq "taomni-cli.exe" })
    if ($siblings.Count -ne 1 -or $siblings[0].FullName -ne $companion) {
      throw "The Windows installer contains a duplicate or misplaced CLI"
    }
    $format = if ($directory -eq $nsisDir) { "nsis" } else { "msi" }
    $inventory[$format].payload = @{
      taomni = Get-WindowsReleaseInput $executables[0].FullName
      "taomni-cli" = Get-WindowsReleaseInput $companion
    }
    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $companion).Hash
    if ($cliHash -and $cliHash -ne $digest) { throw "NSIS and MSI companion CLI payloads differ" }
    $cliHash = $digest
    Write-Host "Companion CLI SHA256 $digest"
    if (Get-ChildItem -LiteralPath $directory -Recurse -File -Filter acp-fake-agent.exe) {
      throw "The Windows installer contains the ACP integration test fixture"
    }
    if (Get-ChildItem -LiteralPath $directory -Recurse -File -Filter xray.exe) {
      throw "The Windows core installer contains the SocksCap Xray executable"
    }
    if (Get-ChildItem -LiteralPath $directory -Recurse -File -Filter taomni-vnc-key-helper.exe) {
      throw "The Windows installer contains the independently shipped VNC key helper"
    }
    foreach ($name in @("sockscap-helper.exe", "WinDivert.dll", "WinDivert64.sys")) {
      if (Get-ChildItem -LiteralPath $directory -Recurse -File -Filter $name) {
        throw "The Windows core installer contains a module-owned SocksCap file: $name"
      }
    }
    foreach ($name in $dlls) {
      if (Get-ChildItem -LiteralPath $directory -Recurse -File -Filter $name) {
        throw "The Windows core installer contains the Local Voice runtime: $name"
      }
    }
    Write-Host "Verified Windows core installer payload: $directory"
  }
  $inputPath = Join-Path $work "observations.json"
  $inventory | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8NoBOM -LiteralPath $inputPath
  $evidence = @()
  if ($env:GITHUB_ACTIONS -eq "true") {
    $evidence = @(Join-Path $PSScriptRoot "../tauri-artifacts/windows-2022/windows-agent-companion.json")
  }
  & node --test (Join-Path $PSScriptRoot "verify-windows-companions.test.mjs")
  if ($LASTEXITCODE -ne 0) { throw "Windows inventory contracts failed" }
  & node (Join-Path $PSScriptRoot "verify-windows-companions.mjs") $inputPath @evidence
  if ($LASTEXITCODE -ne 0) { throw "The Windows payload does not match this build" }
} finally {
  # $work is a freshly created, absolute child of the temporary directory.
  Remove-Item -LiteralPath $work -Recurse -Force
}
