#!/usr/bin/env python3
"""Write the license texts of everything a release ships.

Usage: third_party_licenses.py cargo|npm > THIRD-PARTY-LICENSES.txt

`cargo` covers the crates the server is built from. `npm` covers the runtime
packages of the dashboard and needs `npm ci` in apps/web first. Run it from
the repository root. Only the standard library is used.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense)", re.IGNORECASE)
SERVER = "kinworth-server"


def cargo_packages():
    host = re.search(r"^host: (.+)$", run("rustc", "-vV"), re.MULTILINE).group(1)
    metadata = json.loads(
        run("cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", host)
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    todo = [package["id"] for package in metadata["packages"] if package["name"] == SERVER]
    seen = set()
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        for dependency in nodes[current]["deps"]:
            # A `null` kind is a normal dependency. Dev dependencies do not ship.
            if any(kind["kind"] in (None, "build") for kind in dependency["dep_kinds"]):
                todo.append(dependency["pkg"])
    for package_id in seen:
        package = packages[package_id]
        if package["source"] is not None:
            yield (
                package["name"],
                package["version"],
                package["license"] or "see license file",
                Path(package["manifest_path"]).parent,
            )


def npm_packages():
    root = Path("apps/web")
    lock = json.loads((root / "package-lock.json").read_text(encoding="utf-8"))
    for path, entry in lock["packages"].items():
        if path and not entry.get("dev") and not entry.get("optional"):
            name = path.rsplit("node_modules/", 1)[-1]
            yield name, entry["version"], entry.get("license", "see license file"), root / path


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True).stdout


def license_files(folder):
    """License files of a package, including those of C code it bundles."""
    folders = [folder, *(child for child in sorted(folder.iterdir()) if child.is_dir())]
    return [
        file
        for current in folders
        for file in sorted(current.iterdir())
        if file.is_file() and LICENSE_FILE.match(file.name)
    ]


def main():
    sources = {"cargo": cargo_packages, "npm": npm_packages}
    if len(sys.argv) != 2 or sys.argv[1] not in sources:
        raise SystemExit(__doc__)
    for name, version, license_id, folder in sorted(sources[sys.argv[1]]()):
        print(f"{'=' * 78}\n{name} {version} ({license_id})\n{'=' * 78}\n")
        for file in license_files(folder):
            print(file.read_text(encoding="utf-8", errors="replace").strip(), end="\n\n")


if __name__ == "__main__":
    main()
