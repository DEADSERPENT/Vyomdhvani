# The release gate: everything that must pass before an installer is built and shipped. Run it on a machine that has what the
# hosted CI runners do not: the Steam Audio library, the private test music, ffmpeg for the reference measurements, and an audio
# endpoint. Nothing in it may skip silently; a missing prerequisite fails the gate.
#
#   powershell -File tools\release-gate.ps1            full gate
#   powershell -File tools\release-gate.ps1 -Quick     without the frontend browser checks
param([switch]$Quick)
$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "..")
Set-Location $root

function Step($name, [scriptblock]$body) {
    Write-Host "`n== $name" -ForegroundColor Cyan
    & $body
    if ($LASTEXITCODE) { throw "gate failed at: $name" }
}

Step "ffmpeg is available (reference measurements need it)" { ffmpeg -version | Select-Object -First 1 }
Step "Format" { cargo fmt --all -- --check }
Step "Clippy, warnings are errors" { cargo clippy --workspace --all-targets --locked -- -D warnings }
Step "Dependency policy: advisories, bans, licences, sources" { cargo deny check }

$env:VYOM_REQUIRE_SDK = "1"
$env:VYOM_REQUIRE_TEST_AUDIO = "1"
$env:VYOM_REQUIRE_FFMPEG = "1"
Step "Rust tests, release, with every reference required" { cargo test --release --workspace --locked }

Push-Location frontend
Step "Frontend type check" { npm run typecheck }
Step "Frontend tests" { npm test }
Step "Frontend build" { npm run build }
if (-not $Quick) {
    Write-Host "`nBrowser checks need the preview: npm run dev -- --port 1421 (in another window)" -ForegroundColor Yellow
    Step "Accessibility audit (axe and keyboard focus)" { node scripts/a11y-audit.mjs http://127.0.0.1:1421 }
    Step "Visual regression of the audio controls" { node scripts/control-visual.mjs http://127.0.0.1:1421 }
}
Pop-Location

Write-Host "`nThe release gate passed." -ForegroundColor Green
Write-Host "Still manual before shipping: the two-hour soak (docs/graph-engine.md), a clean-machine install, and the hardware matrix (docs/hardware-matrix.md)."
