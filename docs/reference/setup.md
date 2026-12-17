# Vyomdhvani Setup

Developer: Deadserpent Studios. One window that installs, updates, repairs, modifies, verifies and removes Vyomdhvani.

## What it is

`setup/` is a small Tauri 2 application (WebView2 with our own HTML, CSS and SVG; no bitmaps, so artwork is sharp at any display
scale). It carries the whole application as a compressed payload with a manifest of every file's size and CRC-32. The same executable
is installed beside the application as `Vyomdhvani Setup.exe` and registered with Windows, so Apps and features opens it again for
Modify and Uninstall.

| Piece | Where |
|---|---|
| Interface (screens, artwork, splash) | `setup/ui/` (`app.js`, `art.js`, `style.css`, `splash.html`) |
| Operations (extract, verify, shortcuts, file types, registry, removal) | `setup/src-tauri/src/ops.rs` |
| Window and commands, silent mode | `setup/src-tauri/src/main.rs` |
| Payload packer | `setup/pack_payload.py` (file list comes from `app/src-tauri/tauri.conf.json`) |
| Build everything into `dist/` | `tools/build-installer.ps1` |
| End-to-end test | `setup/test_lifecycle.ps1` |

## Screens

Install (welcome, optional Customize drawer, progress, done) · Maintenance (Update, Repair, Modify, Verify, Uninstall) · Modify ·
Uninstall (keep or delete saved data, with a confirmation for complete removal) · progress and result screens · "Vyomdhvani is open"
prompt that closes the app on request. A splash card opens first (800 x 440, 1600 x 880 at 2x): the product name dominant, a one-line description, a small version label, the
real start-up status and a progress bar that follows the real stages, and a single small copyright line; the full-height illustration
(480 x 438, drawn to that exact size so it is never scaled or cropped) is on the right. Setup and the workstation each have their own
illustration. Stages are announced by the backend as they begin (`boot_state` and the `boot` event), so the splash never shows a stage
that is not happening. Reduced-motion preferences are honoured.

Each moment has its own vector artwork: *orbit* (listening room), *ribbons* (signal that fills with progress), *resonance* (rings and
a turning scale on completion), *console* (dials and meters), *dissolve* (the orbit drifting apart on removal), *aurora*
(Setup splash: a sun over ridges drawn as waveforms that carry its ripples) and *wavefront* (workstation splash: nested spheres,
speakers placed by azimuth and elevation, measurement ticks). All are generated in `art.js`.

## What it does to the machine

* Installs per user (`%LOCALAPPDATA%\Vyomdhvani` by default, or a chosen folder); no administrator rights.
* Files are written to `.part` files, checked against their CRC-32 while they are written, then moved into place; a damaged package
  is refused before anything is replaced.
* Registers the Apps and features entry (name, publisher, version, size, icon, modify and uninstall commands) under HKCU.
* Optional desktop and Start Menu shortcuts (the user's real, possibly OneDrive-redirected, folders).
* Optional file types: WAV, FLAC, AIFF, OGG, Opus, M4A. MP3 and MP4 are left with the user's player. Previous defaults are backed up
  and restored on removal, and a type the user has since given to another player is left alone.
* **Verify** checks every installed file's size and CRC-32 against the manifest, the registration and the WebView2 Runtime.
* **Repair** reinstalls the files at the installed version. **Update** installs a newer Setup's version. **Modify** changes shortcuts
  and file types without copying program files.
* **Uninstall** removes the manifest's files, shortcuts, file types and registration. Audio files are never read or removed. Complete
  removal also deletes the saved settings (`%APPDATA%` and `%LOCALAPPDATA%` under `dev.vyomdhvani.studio`) after confirmation.
  The uninstaller runs from a temporary copy so it can remove its own installed copy.

## Silent mode

```text
"Vyomdhvani.exe" --silent --dir C:\Path [--no-desktop] [--no-start] [--assoc] [--mode install|update|repair|modify]
"Vyomdhvani.exe" --silent --verify
"Vyomdhvani.exe" --silent --uninstall [--complete]
```

Exit codes: 0 success, 1 failed, 4 installed or verified with problems. A log is written to `%TEMP%\vyomdhvani-setup.log`.

## Building

```text
powershell -File tools\build-installer.ps1
```

Builds the application and MSI, packs the payload, builds Setup, and copies `dist\Vyomdhvani.exe`, `dist\installer\Vyomdhvani.exe`
(Setup) and `dist\installer\Vyomdhvani.msi`.

## Verified

`setup/test_lifecycle.ps1` installs to a temporary folder and checks 23 things: every file and the registry entry, shortcuts and file
types, a clean verify, detection of one damaged and one deleted file, repair, modify, uninstall, and that an unrelated user file is
untouched. It passed on the final build. The interface was driven through the real window (install, verify, remove) and captured.

Not covered: signing (the installer is unsigned until a certificate is supplied) and a machine-wide install (the MSI is the
machine-wide route).

## Third-party notices

Settings, About, Third-party notices opens a dialog that reads the notice files installed beside the application (`licenses/`):
the Steam Audio licence (Apache-2.0, with Valve Corporation's copyright as stated in the SDK header), Steam Audio's own third-party
notices (Intel IPP and FFTS among them), the bundled HRTF data terms, the open-source component list and the product notice. The
splash screens carry no third-party credits. `setup/test_lifecycle.ps1` checks that every one of these files is installed.
