# Builds everything that ships, in order, and puts it in dist/ under plain names:
#   dist\Vyomdhvani.exe                 the workstation
#   dist\installer\Vyomdhvani.exe       Vyomdhvani Setup (install, update, repair, modify, verify, uninstall)
#   dist\installer\Vyomdhvani.msi       machine-wide package
#
#   powershell -File tools\build-installer.ps1
#
# Signing: with a code-signing certificate in the user's certificate store (or on its token), name it by its thumbprint
#   $env:VYOM_SIGN_THUMBPRINT = "..."
# and the application, the MSI and Setup are signed and time-stamped, each before it goes into the next. Without it they are built
# unsigned. No key or password is ever read by this script.
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $root


$thumb = ($env:VYOM_SIGN_THUMBPRINT -replace "\s", "").ToUpper()
$stamp = if ($env:VYOM_SIGN_TIMESTAMP) { $env:VYOM_SIGN_TIMESTAMP } else { "http://timestamp.digicert.com" }
$extra = @()
if ($thumb) {
  if ($thumb -notmatch "^[0-9A-F]{40}$") { throw "VYOM_SIGN_THUMBPRINT is not a certificate thumbprint" }
  $cert = Get-ChildItem Cert:\CurrentUser\My, Cert:\LocalMachine\My -CodeSigningCert | Where-Object { $_.Thumbprint -eq $thumb } | Select-Object -First 1
  if (-not $cert) { throw "no code-signing certificate with that thumbprint is installed" }
  if (-not $cert.HasPrivateKey) { throw "that certificate has no private key here" }
  $signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object FullName | Select-Object -Last 1
  if (-not $signtool) { throw "signtool.exe is missing: install the Windows SDK" }
  # the bundler signs the application before it packs it, then the MSI
  $conf = Join-Path $env:TEMP "vyomdhvani-sign.conf.json"
  $json = @{ bundle = @{ windows = @{ certificateThumbprint = $thumb; digestAlgorithm = "sha256"; timestampUrl = $stamp } } } | ConvertTo-Json -Depth 5
  [IO.File]::WriteAllText($conf, $json)
  $extra = @("--", "--config", $conf)
  Write-Host "signing as $($cert.Subject)"
}
else { Write-Host "no certificate named: the files are built unsigned" }

Write-Host "1/4 application and MSI"
Push-Location app; npm run build @extra; if ($LASTEXITCODE) { throw "app build failed" }; Pop-Location

Write-Host "2/4 payload"
python setup\pack_payload.py; if ($LASTEXITCODE) { throw "payload failed" }

Write-Host "3/4 Vyomdhvani Setup"
cargo build --release -p vyomdhvani-setup; if ($LASTEXITCODE) { throw "setup build failed" }

if ($thumb) {
  & $signtool.FullName sign /sha1 $thumb /fd SHA256 /tr $stamp /td SHA256 target\release\vyomdhvani-setup.exe
  if ($LASTEXITCODE) { throw "signing Setup failed" }
}

Write-Host "4/4 dist"
New-Item -ItemType Directory -Force dist\installer | Out-Null
Copy-Item target\release\Vyomdhvani.exe dist\Vyomdhvani.exe -Force
Copy-Item target\release\vyomdhvani-setup.exe dist\installer\Vyomdhvani.exe -Force
Copy-Item (Get-ChildItem target\release\bundle\msi\*.msi | Select-Object -First 1).FullName dist\installer\Vyomdhvani.msi -Force
Get-ChildItem dist, dist\installer -File | Select-Object Name, @{n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } } | Format-Table | Out-String | Write-Host
if ($thumb) {
  foreach ($f in "dist\Vyomdhvani.exe", "dist\installer\Vyomdhvani.exe", "dist\installer\Vyomdhvani.msi") {
    $s = Get-AuthenticodeSignature $f
    if ($s.SignerCertificate.Thumbprint -ne $thumb -or -not $s.TimeStamperCertificate -or $s.Status -in "NotSigned", "HashMismatch") { throw "$f is not signed as it should be: $($s.Status)" }
    Write-Host "signed: $f ($($s.Status))"
  }
}
