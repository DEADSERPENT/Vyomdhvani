# Builds everything that ships, in order, and puts it in dist/ under plain names:
#   dist\Vyomdhvani.exe                 the workstation
#   dist\installer\Vyomdhvani.exe       Vyomdhvani Setup (install, update, repair, modify, verify, uninstall)
#   dist\installer\Vyomdhvani.msi       machine-wide package
#
#   powershell -File tools\build-installer.ps1
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $root

# One copy of the splash artwork: the application's. The setup window uses the same file, copied in at build time.
Copy-Item frontend\public\splash-art.js setup\ui\art.js -Force

Write-Host "1/4 application and MSI"
Push-Location app; npm run build; if ($LASTEXITCODE) { throw "app build failed" }; Pop-Location

Write-Host "2/4 payload"
python setup\pack_payload.py; if ($LASTEXITCODE) { throw "payload failed" }

Write-Host "3/4 Vyomdhvani Setup"
cargo build --release -p vyomdhvani-setup; if ($LASTEXITCODE) { throw "setup build failed" }

Write-Host "4/4 dist"
New-Item -ItemType Directory -Force dist\installer | Out-Null
Copy-Item target\release\Vyomdhvani.exe dist\Vyomdhvani.exe -Force
Copy-Item target\release\vyomdhvani-setup.exe dist\installer\Vyomdhvani.exe -Force
Copy-Item (Get-ChildItem target\release\bundle\msi\*.msi | Select-Object -First 1).FullName dist\installer\Vyomdhvani.msi -Force
Get-ChildItem dist, dist\installer -File | Select-Object Name, @{n = "MB"; e = { [math]::Round($_.Length / 1MB, 1) } } | Format-Table | Out-String | Write-Host
