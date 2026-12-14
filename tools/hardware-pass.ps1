<#
.SYNOPSIS
  Hardware pass for one audio endpoint: capability probe, real playback, channel test and a CPU benchmark,
  written to a dated report in docs\hardware-results.

.DESCRIPTION
  Uses the engine's own command-line tool (target\release\audio-lab.exe), so it exercises the same WASAPI
  code as the app. Plays quietly: the app volume is capped by -Volume and nothing runs louder than the
  Windows volume you already have. Use -NoSound to probe without playing anything.

  The script can report what the engine sent (underruns, buffer, per-channel peaks). Whether a speaker
  actually sounded is only known by listening, so with -Ask it prompts you and records your answers.

.EXAMPLE
  .\tools\hardware-pass.ps1 -Device "Realtek"
  .\tools\hardware-pass.ps1 -Device "OnePlus" -Ask
  .\tools\hardware-pass.ps1 -Device "HDMI" -Layout 5.1 -Ask
  .\tools\hardware-pass.ps1 -Device "USB" -NoSound
#>
param(
  [Parameter(Mandatory = $true)][string]$Device,
  [ValidateSet("stereo", "5.1", "7.1")][string]$Layout = "stereo",
  [int]$Seconds = 6,
  [ValidateRange(0.01, 1.0)][double]$Volume = 0.3,
  [string]$Track,
  [switch]$Ask,
  [switch]$NoSound
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$lab = Join-Path $root "target\release\audio-lab.exe"
if (-not (Test-Path $lab)) { throw "audio-lab.exe not found. Build it first: cargo build --release -p audio-lab" }

if (-not $Track) {
  $t = Get-ChildItem (Join-Path $root "Test Audio") -File -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($t) { $Track = $t.FullName }
}
if (-not $NoSound -and (-not $Track -or -not (Test-Path $Track))) { throw "No test track. Pass -Track <file> or put one in 'Test Audio'." }

function Run($lab_args) {
  # audio-lab reports progress on stderr; that is output here, not an error.
  $old = $ErrorActionPreference; $ErrorActionPreference = "Continue"
  try { return ((& $lab @lab_args 2>&1 | ForEach-Object { "$_" }) -join "`n").TrimEnd() } finally { $ErrorActionPreference = $old }
}

$stamp = Get-Date -Format "yyyy-MM-dd_HHmm"
$safe = ($Device -replace "[^A-Za-z0-9]+", "_").Trim("_")
$outDir = Join-Path $root "docs\hardware-results"
New-Item -ItemType Directory -Force $outDir | Out-Null
$report = Join-Path $outDir "$stamp-$safe.md"

$list = Run @("device", "list")
if ($list -notmatch [regex]::Escape($Device)) {
  Write-Host "No endpoint matching '$Device' is connected right now. Connected endpoints:"; Write-Host $list; exit 2
}

$os = Get-CimInstance Win32_OperatingSystem
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
$sys = Get-CimInstance Win32_ComputerSystem

$md = New-Object System.Collections.Generic.List[string]
$md.Add("# Hardware pass: $Device")
$md.Add("")
$md.Add("- Date: $(Get-Date -Format 'yyyy-MM-dd HH:mm')")
$md.Add("- Machine: $($sys.Manufacturer) $($sys.Model), $($cpu.Name.Trim()), $($cpu.NumberOfLogicalProcessors) threads")
$md.Add("- OS: $($os.Caption) $($os.Version)")
$md.Add("- Engine tool: audio-lab built $((Get-Item $lab).LastWriteTime.ToString('yyyy-MM-dd HH:mm'))")
$md.Add("")

Write-Host "[1/4] Capability probe"
$probe = Run @("device", "probe", $Device)
$md.Add("## Capability probe"); $md.Add('```'); $md.Add($probe); $md.Add('```'); $md.Add("")
$md.Add("Accepted means Windows takes the format for this endpoint. It does not prove that many physical speakers exist.")
$md.Add("")

Write-Host "[2/4] CPU benchmark (silent)"
$bench = Run @("benchmark", "--mode", "upmix-7.1", "--seconds", "10")
$md.Add("## Render speed (no sound)"); $md.Add('```'); $md.Add($bench); $md.Add('```'); $md.Add("")

$failures = 0
if (-not $NoSound) {
  $vol = Run @("volume", "--device", $Device)
  $md.Add("## Playback"); $md.Add(""); $md.Add("Windows endpoint volume: $vol; app volume capped at $Volume."); $md.Add("")
  Write-Host "[3/4] Playing $Seconds s of music on '$Device' (quiet)"
  $play = Run @("play", $Track, "--device", $Device, "--volume", "$Volume", "--secs", "$Seconds", "--seek", "30")
  $done = ($play -split "`n" | Where-Object { $_ -match "^done:" } | Select-Object -Last 1)
  if ($play -match "error|failed") { $failures++ }
  if ($done -match "underruns (\d+)" -and [int]$Matches[1] -gt 0) { $failures++ }
  $md.Add('```'); $md.Add((($play -split "`n") | Select-Object -First 2) -join "`n"); $md.Add("..."); $md.Add($done); $md.Add('```'); $md.Add("")
  $heardMusic = $null
  if ($Ask) { $heardMusic = Read-Host "Did you hear the music from '$Device'? (y/n)" }

  Write-Host "[4/4] Channel test: $Layout (one channel at a time, -30 dBFS)"
  $ct = Run @("channel-test", "--layout", $Layout, "--device", $Device)
  $ctDone = ($ct -split "`n" | Where-Object { $_ -match "^done:" } | Select-Object -Last 1)
  if ($ct -match "error|failed") { $failures++ }
  if ($ctDone -match "underruns (\d+)" -and [int]$Matches[1] -gt 0) { $failures++ }
  $md.Add("## Channel test ($Layout)"); $md.Add('```'); $md.Add((($ct -split "`n") | Select-Object -First 1) -join "`n"); $md.Add("..."); $md.Add($ctDone); $md.Add('```'); $md.Add("")
  $channelAnswer = $null
  if ($Ask) { $channelAnswer = Read-Host "Did each speaker sound in turn, in order, and only one at a time? (y/n, or describe)" }

  $md.Add("## What you heard")
  if ($Ask) {
    $md.Add("- Music: $heardMusic"); $md.Add("- Channel test: $channelAnswer")
    if ($heardMusic -notmatch "^[yY]" -or $channelAnswer -notmatch "^[yY]") { $failures++ }
  } else {
    $md.Add("Not recorded (run with -Ask). The figures above are what the engine sent, not proof that a speaker sounded.")
  }
  $md.Add("")
}

$md.Add("## Result")
$md.Add($(if ($NoSound) { "Probe and benchmark only; nothing was played." } elseif ($failures -eq 0) { "No problems found." } else { "$failures problem(s) found; see above." }))
Set-Content -Path $report -Value $md -Encoding utf8
Write-Host ""
Write-Host "Report: $report"
if ($failures -gt 0) { exit 1 }
