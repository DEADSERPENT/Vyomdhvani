"""Builds the Microsoft Store package: dist/store/Vyomdhvani_<version>_x64.msix

    python tools/build_store_package.py --identity-name <Package/Identity/Name> --publisher "<Package/Identity/Publisher>"

Both identity values come from Partner Center (Product management > Product identity) once the name Vyomdhvani is reserved.
The Store signs the package when it is uploaded, so the file is not signed here. Run `node tools/store-assets.mjs dist/store`
first (images) and `tools/build-installer.ps1` (the application). Deadserpent Studios.
"""
import argparse
import json
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TAURI = ROOT / "app" / "src-tauri"
STORE = ROOT / "dist" / "store"
SDK = Path(r"C:\Program Files (x86)\Windows Kits\10\bin")

ap = argparse.ArgumentParser()
ap.add_argument("--identity-name", default="DeadserpentStudios.Vyomdhvani")
ap.add_argument("--publisher", default="CN=00000000-0000-0000-0000-000000000000")
ap.add_argument("--publisher-display-name", default="Deadserpent Studios")
args = ap.parse_args()

conf = json.loads((TAURI / "tauri.conf.json").read_text(encoding="utf-8"))
sdk_conf = json.loads((TAURI / "tauri.sdk.conf.json").read_text(encoding="utf-8"))
version = conf["version"] + ".0"  # the Store wants four parts, and the last must be 0

tools = sorted(SDK.glob("*/x64"), reverse=True)
makeappx = next((t / "makeappx.exe" for t in tools if (t / "makeappx.exe").exists()), None)
makepri = next((t / "makepri.exe" for t in tools if (t / "makepri.exe").exists()), None)
if not makeappx or not makepri:
    sys.exit("Windows SDK (makeappx, makepri) not found")

exe = ROOT / "dist" / "Vyomdhvani.exe"
if not exe.exists() or exe.read_bytes() != (ROOT / "target" / "release" / "Vyomdhvani.exe").read_bytes():
    sys.exit("dist/Vyomdhvani.exe is missing or older than the release build: run tools/build-installer.ps1")
if not (STORE / "assets").exists():
    sys.exit("run: node tools/store-assets.mjs dist/store")

stage = STORE / "package"
if stage.exists():
    shutil.rmtree(stage)
stage.mkdir(parents=True)

# the application and the same resources Setup and the MSI install
shutil.copy2(exe, stage / "Vyomdhvani.exe")
resources = {**conf["bundle"].get("resources", {}), **sdk_conf["bundle"].get("resources", {})}
for src_rel, dest in resources.items():
    src = (TAURI / src_rel).resolve()
    if not src.exists():
        sys.exit(f"resource missing: {src}")
    out = stage / dest.replace("\\", "/")
    out.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, out)
shutil.copytree(STORE / "assets", stage / "Assets")

audio = ["wav", "flac", "aif", "aiff", "ogg", "opus", "m4a", "mp3"]
types = "".join(f"<uap:FileType>.{e}</uap:FileType>" for e in audio)
manifest = f'''<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
         xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
         IgnorableNamespaces="uap rescap">
  <Identity Name="{args.identity_name}" Publisher="{args.publisher}" Version="{version}" ProcessorArchitecture="x64"/>
  <Properties>
    <DisplayName>Vyomdhvani</DisplayName>
    <PublisherDisplayName>{args.publisher_display_name}</PublisherDisplayName>
    <Logo>Assets\\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.17763.0" MaxVersionTested="10.0.26100.0"/>
  </Dependencies>
  <Resources><Resource Language="en-us"/></Resources>
  <Applications>
    <Application Id="Vyomdhvani" Executable="Vyomdhvani.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="Vyomdhvani" Description="Spatial audio workstation for sound designers and engineers. Sound Beyond Boundaries."
                          BackgroundColor="#11100F" Square150x150Logo="Assets\\Square150x150Logo.png" Square44x44Logo="Assets\\Square44x44Logo.png">
        <uap:DefaultTile Wide310x150Logo="Assets\\Wide310x150Logo.png" Square71x71Logo="Assets\\Square71x71Logo.png" Square310x310Logo="Assets\\Square310x310Logo.png"/>
        <uap:SplashScreen Image="Assets\\SplashScreen.png" BackgroundColor="#11100F"/>
      </uap:VisualElements>
      <Extensions>
        <uap:Extension Category="windows.fileTypeAssociation">
          <uap:FileTypeAssociation Name="vyomdhvaniaudio">
            <uap:DisplayName>Audio file</uap:DisplayName>
            <uap:SupportedFileTypes>{types}</uap:SupportedFileTypes>
          </uap:FileTypeAssociation>
        </uap:Extension>
      </Extensions>
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust"/>
  </Capabilities>
</Package>
'''
(stage / "AppxManifest.xml").write_text(manifest, encoding="utf-8")

# the resource index lets Windows pick the right scale of every image
cfg = STORE / "priconfig.xml"
subprocess.run([str(makepri), "createconfig", "/cf", str(cfg), "/dq", "en-US", "/o"], check=True, stdout=subprocess.DEVNULL)
subprocess.run([str(makepri), "new", "/pr", str(stage), "/cf", str(cfg), "/mn", str(stage / "AppxManifest.xml"), "/of", str(stage / "resources.pri"), "/o"], check=True, stdout=subprocess.DEVNULL)
cfg.unlink()

out = STORE / f"Vyomdhvani_{version}_x64.msix"
subprocess.run([str(makeappx), "pack", "/d", str(stage), "/p", str(out), "/o"], check=True, stdout=subprocess.DEVNULL)
print(f"{out.name}: {out.stat().st_size / 1e6:.1f} MB  identity {args.identity_name}  publisher {args.publisher}")
