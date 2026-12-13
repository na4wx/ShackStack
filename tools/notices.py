#!/usr/bin/env python3
"""Writes dist-meta/sbom.cdx.json (CycloneDX 1.5) and THIRD-PARTY-NOTICES.txt
from the locked dependency graph. Lists what is locked, including build-only
and test-only packages; it is not a legal review."""
import json, subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "dist-meta"
OUT.mkdir(exist_ok=True)

def run(*cmd, cwd=ROOT):
    return subprocess.run(cmd, cwd=cwd, check=True, capture_output=True, text=True).stdout

components, texts, missing = [], {}, []

def add(kind, name, version, licence, folder):
    components.append({"type": "library", "name": name, "version": version,
                       "purl": f"pkg:{kind}/{name}@{version}",
                       "licenses": [{"expression": licence}] if licence else []})
    files = []
    if folder and folder.is_dir():
        files = sorted(p for p in folder.iterdir()
                       if p.is_file() and p.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")))
    if not files:
        missing.append(f"{name} {version} ({licence or 'no licence declared'})")
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(f"{name} {version}")

meta = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked"))
for p in meta["packages"]:
    if p["source"]:
        add("cargo", p["name"], p["version"], p["license"], Path(p["manifest_path"]).parent)

for licence, packages in json.loads(run("corepack", "pnpm", "licenses", "list", "--prod", "--json")).items():
    for p in packages:
        for version, path in zip(p["versions"], p["paths"]):
            add("npm", p["name"], version, licence, Path(path))

vendor = ROOT / "modules/modes/ft8/vendor/ft8_lib"
add("generic", "ft8_lib", "9fec6ca", "MIT", vendor)
texts.setdefault((vendor / "VENDORED.md").read_text(), []).append("ft8_lib and KISS FFT")

fldigi = ROOT / "modules/modes/fldigi/vendor/fldigi"
add("generic", "fldigi", "e7c3ab3", "GPL-3.0-or-later", fldigi)
texts.setdefault((fldigi / "VENDORED.md").read_text(), []).append("fldigi modems")

wsjtx = ROOT / "modules/modes/wsjtx/vendor/wsjtx"
add("generic", "wsjtx", "b4f9a43", "GPL-3.0-or-later", wsjtx)
texts.setdefault((wsjtx / "VENDORED.md").read_text(), []).append("WSJT-X signal code")

for name, version, licence, where in [
    ("js8call", "a7ff1be", "GPL-3.0-or-later", "modules/modes/js8"),
    ("codec2", "d582201", "LGPL-2.1", "modules/modes/digital-voice"),
    ("libm17", "c749bb4", "GPL-2.0-or-later", "modules/modes/digital-voice"),
    ("ardopcf", "e27af04", "MIT", "modules/modes/ardop"),
    ("cty.dat", "20261130", "MIT", "crates/services/vendor/cty"),
    ("whisper.cpp", "c331e9c", "MIT", "crates/transcribe/vendor/whisper"),
]:
    folder = ROOT / where
    add("generic", name, version, licence, folder)
    notes = list(folder.rglob("VENDORED.md")) + list(folder.rglob("LICENSE")) + list(folder.rglob("COPYING"))
    for note in notes[:6]:
        texts.setdefault(note.read_text(errors="replace").strip(), []).append(name)

(OUT / "sbom.cdx.json").write_text(json.dumps(
    {"bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1, "components": components}, indent=1))
with open(OUT / "THIRD-PARTY-NOTICES.txt", "w") as f:
    f.write("Third-party software notices\n\n")
    for text, users in sorted(texts.items(), key=lambda kv: kv[1][0]):
        f.write("=" * 72 + "\n" + ", ".join(sorted(set(users))) + "\n\n" + text + "\n\n")
    if missing:
        f.write("=" * 72 + "\nNo licence file found in the package (add the text by hand before release):\n")
        f.write("\n".join(sorted(missing)) + "\n")
print(f"{len(components)} components, {len(texts)} licence texts, {len(missing)} without a licence file")
