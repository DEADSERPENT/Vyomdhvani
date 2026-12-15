"""Packs the application into the payload that Vyomdhvani Setup carries.

    python setup/pack_payload.py            # after the app has been built (npm run build in app/)

The file list comes from the app's own Tauri config (resources, plus the SDK override that adds phonon.dll), so there is one
source of truth. Output: setup/src-tauri/payload.bin

    VYOMPAY1 | u32 manifest length | manifest (JSON: version, files with size and CRC-32) | zlib stream of the files, in order

The manifest travels with the payload, so the installed copy of Setup can verify every installed file against it.
Deadserpent Studios.
"""
import json
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TAURI = ROOT / "app" / "src-tauri"


def load(name):
    return json.loads((TAURI / name).read_text(encoding="utf-8"))


conf = load("tauri.conf.json")
sdk = load("tauri.sdk.conf.json")
version = conf["version"]

files = []  # (dest, src)
exe = ROOT / "target" / "release" / "Vyomdhvani.exe"
if not exe.exists():
    sys.exit(f"{exe} is missing: build the app first (npm run build, in app/)")
files.append(("Vyomdhvani.exe", exe))

resources = {}
resources.update(conf["bundle"].get("resources", {}))
resources.update(sdk["bundle"].get("resources", {}))
for src_rel, dest in resources.items():
    src = (TAURI / src_rel).resolve()
    if not src.exists():
        sys.exit(f"resource missing: {src}")
    files.append((dest.replace("\\", "/"), src))

# the programme first, then the audio components, then everything else, so the progress stages read in order
def rank(item):
    d = item[0]
    return 0 if d == "Vyomdhvani.exe" else 1 if d == "phonon.dll" or d.startswith("hrtf/") else 2


files.sort(key=lambda f: (rank(f), f[0]))

manifest = {"version": version, "files": [], "total": 0}
blobs = []
for dest, src in files:
    data = src.read_bytes()
    manifest["files"].append({"path": dest, "size": len(data), "crc": zlib.crc32(data) & 0xFFFFFFFF})
    manifest["total"] += len(data)
    blobs.append(data)

comp = zlib.compressobj(9)
body = b"".join(comp.compress(b) for b in blobs) + comp.flush()
head = json.dumps(manifest, separators=(",", ":")).encode("utf-8")
out = TAURI.parent.parent / "setup" / "src-tauri" / "payload.bin"
out.parent.mkdir(parents=True, exist_ok=True)
out.write_bytes(b"VYOMPAY1" + struct.pack("<I", len(head)) + head + body)
print(f"payload: {len(files)} files, {manifest['total'] / 1e6:.1f} MB -> {out.stat().st_size / 1e6:.1f} MB (version {version})")
