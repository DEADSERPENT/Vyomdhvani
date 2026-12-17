# End-to-end check of Vyomdhvani Setup's operations, without a window: install, verify, damage, detect, repair, remove.
#   powershell -File setup\test_lifecycle.ps1 [-Setup <path to vyomdhvani-setup.exe>]
# Uses a temporary install folder; leaves nothing behind. Exit code 0 means every check passed.
param([string]$Setup = (Join-Path $PSScriptRoot "..\target\release\vyomdhvani-setup.exe"))
$ErrorActionPreference = "Stop"
$Setup = (Resolve-Path $Setup).Path
$dir = Join-Path $env:TEMP "vyom-lifecycle-test"
$log = Join-Path $env:TEMP "vyomdhvani-setup.log"
$key = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Vyomdhvani"
$desktop = Join-Path ([Environment]::GetFolderPath("Desktop")) "Vyomdhvani.lnk"
$fails = 0
function Check($name, $ok) { if ($ok) { Write-Host "  ok    $name" } else { Write-Host "  FAIL  $name"; $script:fails++ } }
function Run($args_) { $p = Start-Process -FilePath $Setup -ArgumentList $args_ -Wait -PassThru; return $p.ExitCode }
if (Test-Path $key) { Write-Host "Vyomdhvani is already installed on this machine; refusing to touch it."; exit 2 }
if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }

Write-Host "install"
$code = Run "--silent --dir `"$dir`" --assoc"
Check "install exits 0" ($code -eq 0)
Check "application present" (Test-Path "$dir\Vyomdhvani.exe")
Check "audio component present" (Test-Path "$dir\phonon.dll")
Check "HRTF data present" ((Get-ChildItem "$dir\hrtf" -ErrorAction SilentlyContinue).Count -ge 2)
Check "documents present" (Test-Path "$dir\docs\RELEASE-NOTES.txt")
foreach ($n in "licenses\Steam-Audio-LICENSE.txt", "licenses\Steam-Audio-THIRDPARTY.md", "licenses\HRTF-DATA.md", "licenses\third-party-notices.md", "NOTICE.md") { Check "third-party notice installed: $n" ((Test-Path "$dir\$n") -and ((Get-Item "$dir\$n").Length -gt 500)) }
Check "the Steam Audio licence is the Apache 2.0 text with Valve's copyright" ((Get-Content "$dir\licenses\Steam-Audio-LICENSE.txt" -Raw) -match "Valve Corporation" -and (Get-Content "$dir\licenses\Steam-Audio-LICENSE.txt" -Raw) -match "Apache License")
Check "setup copy kept for Modify and Uninstall" (Test-Path "$dir\Vyomdhvani Setup.exe")
Check "no half-written .part files left" ((Get-ChildItem $dir -Recurse -Filter *.part).Count -eq 0)
$reg = Get-ItemProperty $key
Check "Apps and features entry: name, publisher, version" ($reg.DisplayName -eq "Vyomdhvani" -and $reg.Publisher -eq "Deadserpent Studios" -and $reg.DisplayVersion -eq "0.1.0")
Check "uninstall and modify commands registered" ($reg.UninstallString -like "*--uninstall" -and $reg.ModifyPath -like "*--maintenance")
Check "start menu shortcut" (Test-Path (Join-Path ([Environment]::GetFolderPath("Programs")) "Vyomdhvani.lnk"))
Check "desktop shortcut" (Test-Path $desktop)
Check "file association registered" ((Get-ItemProperty "HKCU:\Software\Classes\.flac")."(default)" -eq "Vyomdhvani.flac")
Check "listed under Default apps (Capabilities and RegisteredApplications)" (((Get-ItemProperty "HKCU:\Software\RegisteredApplications").Vyomdhvani -eq "Software\Vyomdhvani\Capabilities") -and ((Get-ItemProperty "HKCU:\Software\Vyomdhvani\Capabilities\FileAssociations").".flac" -eq "Vyomdhvani.flac"))

Write-Host "verify"
Check "a fresh install verifies clean" ((Run "--silent --verify") -eq 0)
$bytes = [IO.File]::ReadAllBytes("$dir\phonon.dll"); $bytes[1000] = $bytes[1000] -bxor 0xFF; [IO.File]::WriteAllBytes("$dir\phonon.dll", $bytes)
Remove-Item "$dir\hrtf\subject_003.sofa" -Force
$code = Run "--silent --verify"
Check "a damaged file and a missing file are detected" ($code -eq 4)
Check "the report names both" ((Get-Content $log -Raw) -match "phonon.dll: damaged" -and (Get-Content $log -Raw) -match "subject_003.sofa: missing")

Write-Host "repair"
Check "repair exits 0" ((Run "--silent --dir `"$dir`" --mode repair") -eq 0)
Check "after repair everything verifies" ((Run "--silent --verify") -eq 0)

Write-Host "modify"
Check "modify removes the desktop shortcut and file types" (((Run "--silent --dir `"$dir`" --mode modify --no-desktop") -eq 0) -and -not (Test-Path $desktop) -and ((Get-ItemProperty "HKCU:\Software\Classes\.flac")."(default)" -ne "Vyomdhvani.flac"))

Write-Host "uninstall"
$user = Join-Path $env:TEMP "vyom-userdata-probe.txt"; "x" | Set-Content $user   # stands in for a user's own file: must survive
Check "uninstall exits 0" ((Run "--silent --uninstall") -eq 0)
Check "files removed" (-not (Test-Path "$dir\Vyomdhvani.exe") -and -not (Test-Path "$dir\phonon.dll"))
Check "default-apps registration removed" (-not (Test-Path "HKCU:\Software\Vyomdhvani\Capabilities") -and -not (Get-ItemProperty "HKCU:\Software\RegisteredApplications" -ErrorAction SilentlyContinue).Vyomdhvani)
Check "registration removed" (-not (Test-Path $key))
Check "shortcuts removed" (-not (Test-Path (Join-Path ([Environment]::GetFolderPath("Programs")) "Vyomdhvani.lnk")))
Check "the user's own file was not touched" (Test-Path $user)
Remove-Item $user -Force
if (Test-Path $dir) { Get-ChildItem $dir -Recurse | Out-Null; Remove-Item $dir -Recurse -Force }
if ($fails) { Write-Host "`n$fails check(s) failed"; exit 1 } else { Write-Host "`nall checks passed" }
