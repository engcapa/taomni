# Keep the comparison aligned with the standard QA runtime tools.
$ErrorActionPreference = 'Stop'
$perl = 'C:\Strawberry\perl\bin\perl.exe'
if (-not (Test-Path $perl)) { choco install strawberryperl --yes --no-progress }
& $perl -MIPC::Cmd -e 'print "Perl ready"'
if ($LASTEXITCODE -ne 0) { throw 'Complete Perl unavailable' }
"OPENSSL_SRC_PERL=$perl" >> $env:GITHUB_ENV
'C:\Strawberry\perl\bin' >> $env:GITHUB_PATH
$ErrorActionPreference = 'Stop'
$runtimeRoot = "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application"
$runtime = Get-ChildItem -LiteralPath $runtimeRoot -Directory | Where-Object Name -Match '^\d+\.\d+\.\d+\.\d+$' | Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $runtime) { throw 'WebView2 runtime unavailable' }
$zip = Join-Path $env:RUNNER_TEMP 'qa-edgedriver.zip'
$driver = Join-Path $env:RUNNER_TEMP 'qa-edgedriver'
Invoke-WebRequest "https://msedgedriver.microsoft.com/$($runtime.Name)/edgedriver_win64.zip" -OutFile $zip
Expand-Archive -LiteralPath $zip -DestinationPath $driver -Force
$driver >> $env:GITHUB_PATH
$tesseractDir = Join-Path $env:ProgramFiles 'Tesseract-OCR'
$tesseract = Join-Path $tesseractDir 'tesseract.exe'
$installer = Join-Path $env:RUNNER_TEMP 'qa-tesseract-setup.exe'
$download = @{
  Uri = 'https://github.com/tesseract-ocr/tesseract/releases/download/5.5.3/tesseract-ocr-w64-setup-5.5.3.20260724.exe'
  OutFile = $installer
  MaximumRetryCount = 3
  RetryIntervalSec = 15
}
Invoke-WebRequest @download
if ((Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash -ne 'BEE9E3434BD94FD65387D9BE28CD467A41F61B1275383B55B0F59A1331270AE4') {
  throw 'Unexpected Tesseract installer checksum'
}
$install = Start-Process -FilePath $installer -ArgumentList '/S' -Wait -PassThru
if ($install.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $tesseract -PathType Leaf)) {
  throw "Tesseract installation failed (exit $($install.ExitCode); executable: $tesseract)"
}
$tesseractDir >> $env:GITHUB_PATH
