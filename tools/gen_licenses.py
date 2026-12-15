#!/usr/bin/env python3
"""Generate docs/third-party-notices.md from the locked dependency graphs.

Rust: `cargo metadata` (normal + build dependencies of the shipped application crates).
npm:  package.json "license" fields of the installed production dependencies.

Run from the repository root:  python tools/gen_licenses.py
Exits non-zero if any dependency has an unknown or disallowed license, so CI can gate on it.
"""
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)

# Licenses we accept for redistribution in a proprietary desktop product. Weak-copyleft entries
# (MPL-2.0) are allowed with the obligation recorded in the report: keep notices, offer the source
# of any modified MPL files.
ALLOWED = {
    "MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "Unicode-DFS-2016",
    "CC0-1.0", "MPL-2.0", "0BSD", "BSL-1.0", "Unlicense", "MIT-0", "BlueOak-1.0.0", "CC-BY-4.0", "Python-2.0",
    "OFL-1.1", "LGPL-3.0-or-later",
}
# Dual-licensed packages are fine if at least one alternative is allowed.
FLAG_COPYLEFT = {"MPL-2.0", "LGPL-3.0-or-later"}


def split_license(expr: str):
    toks = expr.replace("(", " ").replace(")", " ").replace("/", " OR ").split()
    return [t for t in toks if t not in ("OR", "AND", "WITH")]


def ok(expr: str) -> bool:
    if not expr:
        return False
    alts = [a.strip() for a in expr.replace("(", "").replace(")", "").split(" OR ")]
    for alt in alts:
        parts = [p.strip() for p in alt.replace(" AND ", " & ").split("&")]
        if all(any(t in ALLOWED for t in split_license(p)) for p in parts):
            return True
    return False


def rust_deps():
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked"], text=True, encoding="utf-8"))
    pkgs = {p["id"]: p for p in meta["packages"]}
    workspace = set(meta["workspace_members"])
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, stack = set(), [w for w in workspace if pkgs[w]["name"] in ("vyomdhvani-app", "audio-lab")]
    while stack:
        i = stack.pop()
        if i in seen:
            continue
        seen.add(i)
        for d in nodes[i]["deps"]:
            kinds = {k["kind"] for k in d["dep_kinds"]}
            if kinds <= {"dev"}:
                continue
            stack.append(d["pkg"])
    out = []
    for i in seen:
        p = pkgs[i]
        if i in workspace:
            continue
        out.append((p["name"], p["version"], p.get("license") or "", p.get("repository") or ""))
    return sorted(set(out))


def detect_from_file(folder: str) -> str:
    """Identify a license from a LICENSE file when package.json has no license field."""
    for name in sorted(os.listdir(folder)):
        if name.upper().startswith(("LICENSE", "LICENCE", "COPYING")) and os.path.isfile(os.path.join(folder, name)):
            text = open(os.path.join(folder, name), encoding="utf-8", errors="replace").read(4000).lower()
            if "permission is hereby granted, free of charge" in text:
                return "MIT"
            if "apache license" in text and "version 2.0" in text:
                return "Apache-2.0"
            if "redistribution and use in source and binary forms" in text:
                return "BSD-3-Clause" if "neither the name" in text else "BSD-2-Clause"
            if "permission to use, copy, modify, and/or distribute" in text:
                return "ISC"
    return ""


def npm_deps():
    base = os.path.join(ROOT, "frontend")
    pkg = json.load(open(os.path.join(base, "package.json"), encoding="utf-8"))
    out, seen = [], set()

    def walk(name):
        if name in seen:
            return
        seen.add(name)
        path = os.path.join(base, "node_modules", *name.split("/"), "package.json")
        if not os.path.exists(path):
            return
        d = json.load(open(path, encoding="utf-8"))
        lic = d.get("license") or (d.get("licenses") or [{}])[0].get("type", "")
        if isinstance(lic, dict):
            lic = lic.get("type", "")
        if not lic:
            lic = detect_from_file(os.path.dirname(path))
        out.append((d["name"], d["version"], lic, (d.get("repository") or {}).get("url", "") if isinstance(d.get("repository"), dict) else d.get("repository", "")))
        for dep in (d.get("dependencies") or {}):
            walk(dep)

    for dep in pkg.get("dependencies", {}):
        walk(dep)
    return sorted(set(out))


def main():
    rust = rust_deps()
    npm = npm_deps()
    bad = [(n, v, l) for (n, v, l, _) in rust + npm if not ok(l)]
    copyleft = [(n, v, l) for (n, v, l, _) in rust + npm if ok(l) and any(c in split_license(l) for c in FLAG_COPYLEFT) and not any(a in l for a in ("MIT", "Apache-2.0")) ]

    lines = [
        "# Third-party notices",
        "",
        "Vyomdhvani is developed by **Deadserpent Studios**. It includes the third-party components below.",
        "This file is generated by `tools/gen_licenses.py` from the locked dependency graphs; do not edit by hand.",
        "",
        "## Steam Audio 4.8.1 (bundled binary: phonon.dll)",
        "",
        "HRTF binaural rendering uses Valve's Steam Audio SDK, loaded at run time from `phonon.dll`. Steam Audio is",
        "developed by Valve Corporation and distributed under the Apache License, Version 2.0 (Copyright 2017-2023",
        "Valve Corporation). The licence text ships in `licenses/Steam-Audio-LICENSE.txt`. The SDK's own third-party",
        "notices (including the Intel IPP license, which requires its notice to accompany redistribution) ship in",
        "`licenses/Steam-Audio-THIRDPARTY.md`. Vyomdhvani is not affiliated with or endorsed by Valve Corporation.",
        "",
        "## Weak-copyleft obligations",
        "",
        "MPL-2.0 components (Symphonia) are used unmodified; their notices are reproduced below. If any MPL-2.0",
        "source file is ever modified, that file must be made available under MPL-2.0.",
        "",
        f"## Rust crates ({len(rust)})",
        "",
        "| Crate | Version | License |",
        "|---|---|---|",
    ]
    lines += [f"| {n} | {v} | {l or 'UNKNOWN'} |" for (n, v, l, _) in rust]
    lines += ["", f"## npm packages, production ({len(npm)})", "", "| Package | Version | License |", "|---|---|---|"]
    lines += [f"| {n} | {v} | {l or 'UNKNOWN'} |" for (n, v, l, _) in npm]
    lines += ["", "## Fonts", "", "Instrument Serif and Martian Mono are distributed under the SIL Open Font License 1.1 (via Fontsource).", ""]
    lines += [
        "## Artwork and models", "",
        "The listener head in the Spatial Lab is derived from \"Infinite, 3D Head Scan\" by Lee Perry-Smith "
        "(www.triplegangers.com, Infinite Realities, www.ir-ltd.net), licensed under the Creative Commons "
        "Attribution 3.0 Unported License (https://creativecommons.org/licenses/by/3.0/). It was cropped, scaled and "
        "re-exported by Deadserpent Studios (`tools/head/make_head_asset.py`); the licence text is in "
        "`tools/head/LeePerrySmith_License.txt`.", "",
    ]

    os.makedirs("docs", exist_ok=True)
    with open("docs/third-party-notices.md", "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines))
    print(f"wrote docs/third-party-notices.md: {len(rust)} Rust crates, {len(npm)} npm packages")
    if copyleft:
        print("weak-copyleft only:", ", ".join(f"{n} {v} ({l})" for n, v, l in copyleft))
    if bad:
        print("DISALLOWED OR UNKNOWN LICENSES:")
        for n, v, l in bad:
            print(f"  {n} {v}: {l or 'UNKNOWN'}")
        sys.exit(1)


if __name__ == "__main__":
    main()
