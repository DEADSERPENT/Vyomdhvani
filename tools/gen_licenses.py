
#!/usr/bin/env python3
"""
Generate third-party notices from the Windows release dependency graphs.

Run from the repository root:
    tools\\.venv\\Scripts\\python.exe tools/gen_licenses.py

The report is an inventory and evidence collection, NOT a legal compliance
certification. Missing evidence is explicitly reported.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

from license_expression import get_spdx_licensing


ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "docs" / "third-party-notices.md"
TARGET = "x86_64-pc-windows-msvc"
RELEASE_ROOTS = {"vyomdhvani-app", "vyomdhvani-setup"}

LICENCE_NAMES = {
    "LICENSE", "LICENSE.txt", "LICENSE.md",
    "LICENCE", "LICENCE.txt", "LICENCE.md",
    "COPYING", "COPYING.txt", "COPYING.md",
    "COPYING.LESSER", "COPYING.LESSER.txt",
    "NOTICE", "NOTICE.txt", "NOTICE.md",
}

licensing = get_spdx_licensing()


def fail(message: str) -> None:
    raise RuntimeError(message)


def run(command: list[str]) -> str:
    result = subprocess.run(
        command,
        cwd=ROOT,
        text=True,
        encoding="utf-8",
        errors="replace",
        capture_output=True,
    )
    if result.returncode:
        fail(
            f"Command failed ({result.returncode}): {' '.join(command)}\n"
            f"{result.stdout}\n{result.stderr}"
        )
    return result.stdout


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest().upper()


def normalise_spdx(raw: str) -> str:
    """
    Accept standard SPDX expressions. Handle only the known legacy
    slash-separated two-ID form; do not reinterpret arbitrary slash text.
    """
    value = raw.strip()

    if "/" in value and not any(x in value for x in (" AND ", " OR ", " WITH ")):
        match = re.fullmatch(
            r"\s*([A-Za-z0-9.+-]+)\s*/\s*([A-Za-z0-9.+-]+)\s*",
            value,
        )
        if match:
            left, right = match.groups()
            try:
                licensing.parse(left, validate=True)
                licensing.parse(right, validate=True)
                value = f"{left} OR {right}"
            except Exception:
                pass

    licensing.parse(value, validate=True)
    return value



def read_licence_files(directory: Path) -> list[tuple[Path, bytes]]:
    """Read recognised package-root licence and notice files."""
    found = []

    if not directory.is_dir():
        return found

    prefixes = ("LICENSE", "LICENCE", "COPYING", "NOTICE")

    try:
        for item in directory.iterdir():
            if not item.is_file():
                continue

            upper_name = item.name.upper()

            # Handles LICENSE, LICENSE.txt, LICENSE-MIT,
            # LICENSE-APACHE, COPYING.LESSER, NOTICE.md, etc.
            if not upper_name.startswith(prefixes):
                continue

            data = item.read_bytes()
            if data.strip():
                found.append((item, data))

    except OSError as exc:
        fail(f"Cannot inspect licence files in {directory}: {exc}")

    return sorted(found, key=lambda item: item[0].name.lower())

    found = []
    if not directory.is_dir():
        return found

    try:
        for item in directory.iterdir():
            if item.is_file() and item.name.upper() in LICENCE_NAMES:
                data = item.read_bytes()
                if data.strip():
                    found.append((item, data))
    except OSError as exc:
        fail(f"Cannot inspect licence files in {directory}: {exc}")

    return sorted(found, key=lambda item: item[0].name.lower())


def cargo_inventory():
    metadata = json.loads(run([
        "cargo", "metadata", "--format-version", "1",
        "--locked", "--filter-platform", TARGET,
    ]))

    packages = {p["id"]: p for p in metadata["packages"]}
    nodes = {
        n["id"]: n
        for n in metadata["resolve"]["nodes"]
    }

    roots = [
        p for p in metadata["packages"]
        if p["name"] in RELEASE_ROOTS
        and p["id"] in metadata["workspace_members"]
    ]

    found_roots = {p["name"] for p in roots}
    if found_roots != RELEASE_ROOTS:
        fail(
            f"Expected release roots {sorted(RELEASE_ROOTS)}, "
            f"found {sorted(found_roots)}"
        )

    reachable = set()
    pending = [p["id"] for p in roots]

    while pending:
        package_id = pending.pop()
        if package_id in reachable:
            continue
        if package_id not in nodes or package_id not in packages:
            fail(f"Cargo resolve graph references unknown package: {package_id}")

        reachable.add(package_id)

        for dependency in nodes[package_id].get("deps", []):
            kinds = dependency.get("dep_kinds") or []

            # Keep normal/build/target dependencies. Exclude dev-only edges.
            include = (
                not kinds
                or any(kind.get("kind") != "dev" for kind in kinds)
            )
            if include:
                pending.append(dependency["pkg"])

    workspace_ids = set(metadata["workspace_members"])
    records = []

    for package_id in sorted(reachable):
        package = packages[package_id]
        if package_id in workspace_ids:
            continue

        expression = package.get("license")
        if not expression:
            fail(
                f"Cargo package has no SPDX licence expression: "
                f"{package['name']} {package['version']}"
            )

        try:
            normalised = normalise_spdx(expression)
        except Exception as exc:
            fail(
                f"Invalid SPDX expression for {package['name']} "
                f"{package['version']}: {expression!r}: {exc}"
            )

        manifest = Path(package["manifest_path"])
        package_dir = manifest.parent

        records.append({
            "ecosystem": "Rust",
            "name": package["name"],
            "version": package["version"],
            "expression": expression,
            "normalised": normalised,
            "directory": package_dir,
            "package_id": package_id,
        })

    return records


def resolve_npm_child(parent: str, name: str, package_keys: set[str]):
    current = parent

    while current:
        candidate = f"{current}/node_modules/{name}"
        if candidate in package_keys:
            return candidate
        current = current.rpartition("/node_modules/")[0]

    candidate = f"node_modules/{name}"
    return candidate if candidate in package_keys else None


def platform_matches(entry: dict) -> bool:
    os_values = entry.get("os") or []
    cpu_values = entry.get("cpu") or []

    def matches(values, accepted):
        if not values:
            return True
        positive = [v for v in values if not v.startswith("!")]
        negative = [v[1:] for v in values if v.startswith("!")]

        if any(v in accepted for v in negative):
            return False
        return not positive or any(v in accepted for v in positive)

    return (
        matches(os_values, {"win32"})
        and matches(cpu_values, {"x64", "x86_64"})
    )


def npm_inventory():
    lock_path = ROOT / "frontend" / "package-lock.json"
    if not lock_path.is_file():
        fail(f"Missing npm lockfile: {lock_path}")

    lock = json.loads(lock_path.read_text(encoding="utf-8"))
    if lock.get("lockfileVersion") != 3:
        fail("Expected frontend/package-lock.json lockfileVersion 3")

    package_entries = lock.get("packages", {})
    package_keys = set(package_entries)

    if "" not in package_entries:
        fail("npm lockfile has no root package entry")

    reachable = set()
    pending = [("", package_entries[""])]

    while pending:
        parent_key, parent_entry = pending.pop()

        for field in ("dependencies", "optionalDependencies"):
            for name in (parent_entry.get(field) or {}):
                child_key = resolve_npm_child(
                    parent_key, name, package_keys
                )
                if child_key is None:
                    fail(
                        f"Cannot resolve npm {field} dependency "
                        f"{name!r} from {parent_key or '<root>'}"
                    )

                if child_key in reachable:
                    continue

                child = package_entries[child_key]
                if not platform_matches(child):
                    continue

                reachable.add(child_key)
                pending.append((child_key, child))

    records = []

    for key in sorted(reachable):
        entry = package_entries[key]
        package_dir = ROOT / "frontend" / key
        package_json = package_dir / "package.json"

        if not package_json.is_file():
            fail(f"Missing installed npm package manifest: {package_json}")

        manifest = json.loads(package_json.read_text(encoding="utf-8"))
        expression = manifest.get("license")

        if isinstance(expression, dict):
            expression = expression.get("type")

        if isinstance(expression, list):
            fail(f"Unexpected licence array in {package_json}")

        if expression:
            try:
                normalised = normalise_spdx(expression)
            except Exception as exc:
                fail(
                    f"Invalid npm SPDX expression for {key}: "
                    f"{expression!r}: {exc}"
                )
        else:
            normalised = None

        records.append({
            "ecosystem": "npm",
            "name": manifest.get("name") or key,
            "version": manifest.get("version") or entry.get("version", "?"),
            "expression": expression or "NOT DECLARED IN package.json",
            "normalised": normalised or "UNRESOLVED",
            "directory": package_dir,
            "package_id": key,
        })

    return records


def collect_licence_evidence(records):
    texts = {}
    missing = []

    for record in records:
        files = read_licence_files(record["directory"])
        record["licence_files"] = []

        if not files:
            missing.append(
                f"{record['ecosystem']}: {record['name']} "
                f"{record['version']} — no recognised package-root "
                f"licence/notice file found"
            )
            continue

        for path, data in files:
            digest = sha256(data)
            record["licence_files"].append((path.name, digest))

            if digest not in texts:
                texts[digest] = {
                    "filename": path.name,
                    "content": data.decode("utf-8", errors="replace"),
                    "owners": [],
                }

            texts[digest]["owners"].append(
                f"{record['ecosystem']}: {record['name']} "
                f"{record['version']} ({path.name})"
            )

    return texts, missing


def build_report(records, texts, missing):
    rust = [r for r in records if r["ecosystem"] == "Rust"]
    npm = [r for r in records if r["ecosystem"] == "npm"]

    lines = [
        "# Third-party notices",
        "",
        "Vyomdhvani is developed by **Deadserpent Studios**.",
        "",
        "This document is generated by `tools/gen_licenses.py` from the "
        "locked Windows release dependency graph and npm production "
        "dependency closure.",
        "",
        "> **Important:** This is a dependency and licence-evidence "
        "inventory, not a legal compliance certification. Package "
        "metadata and the presence of licence files do not establish "
        "which files are included in the final binary, whether source "
        "files were modified, or whether every redistribution condition "
        "has been met.",
        "",
        "## Steam Audio 4.8.1",
        "",
        "Vyomdhvani redistributes the Steam Audio Windows x64 runtime "
        "`phonon.dll`. The bundled Apache License 2.0 text is provided "
        "in `licenses/Steam-Audio-LICENSE.txt`. Steam Audio third-party "
        "notices are provided in `licenses/Steam-Audio-THIRDPARTY.md`.",
        "",
        "Steam Audio is a product of Valve Corporation. Vyomdhvani is "
        "not affiliated with, sponsored by, or endorsed by Valve Corporation.",
        "",
        "## Rust release dependencies",
        "",
        f"Reachable external packages: **{len(rust)}**.",
        "",
        "| Crate | Version | Declared licence | Normalised SPDX expression |",
        "|---|---:|---|---|",
    ]

    for r in rust:
        lines.append(
            f"| {r['name']} | {r['version']} | "
            f"{r['expression']} | {r['normalised']} |"
        )

    lines += [
        "",
        "## npm production dependencies",
        "",
        f"Reachable Windows production packages: **{len(npm)}**.",
        "",
        "| Package | Version | Declared licence | Normalised SPDX expression |",
        "|---|---:|---|---|",
    ]

    for r in npm:
        lines.append(
            f"| {r['name']} | {r['version']} | "
            f"{r['expression']} | {r['normalised']} |"
        )

    lines += [
        "",
        "## Package licence and notice files",
        "",
        "The following texts are reproduced from files present in the "
        "local package source directories. Identical files are included "
        "once by SHA-256; all package associations are retained.",
        "",
    ]

    for digest in sorted(texts):
        item = texts[digest]
        lines += [
            f"### {item['filename']} — SHA-256 `{digest}`",
            "",
            "**Packages:**",
        ]
        lines.extend(f"- {owner}" for owner in sorted(set(item["owners"])))
        lines += [
            "",
            "```text",
            item["content"].rstrip(),
            "```",
            "",
        ]

    lines += [
        "## Missing package-local licence evidence",
        "",
    ]

    if missing:
        lines.append(
            "**Review required.** The following packages did not have "
            "a recognised package-root licence/notice file:"
        )
        lines += [f"- {item}" for item in sorted(missing)]
    else:
        lines.append(
            "No missing package-root licence/notice files were detected "
            "by the configured filename scan."
        )

    lines += [
        "",
        "A missing package-local file does not necessarily mean that "
        "the declared licence is invalid. It does mean that this report "
        "does not have that package's own licence/notice file as evidence.",
        "",
        "## Copyleft review",
        "",
        "SPDX expressions are preserved as declared. `AND` means all "
        "listed licence terms apply; `OR` represents alternative "
        "licensing choices; `WITH` preserves an exception. A package "
        "whose expression includes a copyleft alternative is not "
        "automatically treated as requiring that alternative when a "
        "permissive alternative is also declared.",
        "",
        "MPL-2.0 packages require a separate source-file and distribution "
        "review. This inventory does not establish whether covered files "
        "were modified or which MPL-covered files are present in the "
        "distributed product. Do not interpret this report as confirmation "
        "that MPL obligations have been satisfied.",
        "",
        "## Separate product assets and notices",
        "",
        "- HRTF dataset terms and attribution: `licenses/HRTF-DATA.md`.",
        "- Artwork attribution and licence: `NOTICE.md` and "
        "`tools/head/LeePerrySmith_License.txt`.",
        "- Steam Audio third-party notices: "
        "`licenses/Steam-Audio-THIRDPARTY.md`.",
        "",
        "These separately maintained files must be reviewed and included "
        "in the shipped product. Their presence is not verified by this "
        "generator.",
        "",
    ]

    return "\n".join(lines)


def atomic_write(path: Path, content: str):
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, temporary = tempfile.mkstemp(
        prefix=path.name + ".",
        suffix=".tmp",
        dir=path.parent,
        text=True,
    )
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(content)
        os.replace(temporary, path)
    except Exception:
        try:
            os.unlink(temporary)
        except OSError:
            pass
        raise


def main():
    rust = cargo_inventory()
    npm = npm_inventory()
    records = rust + npm

    texts, missing = collect_licence_evidence(records)
    report = build_report(records, texts, missing)

    # The report is useful even when evidence is incomplete, but the
    # non-zero exit code prevents treating it as a clean legal audit.
    atomic_write(OUTPUT, report)

    print(f"Wrote {OUTPUT.relative_to(ROOT)}")
    print(f"Windows release Rust dependencies: {len(rust)}")
    print(f"Windows production npm dependencies: {len(npm)}")
    print(f"Distinct licence/notice file contents: {len(texts)}")
    print(f"Packages missing recognised package-root files: {len(missing)}")

    if missing:
        print("\nREVIEW REQUIRED — missing package-local licence evidence:")
        for item in sorted(missing):
            print(" - " + item)
        return 2

    print("\nInventory generated. This is not a legal compliance certification.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        sys.exit(1)
