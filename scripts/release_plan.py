#!/usr/bin/env python3
"""Choose the next release version for the GitHub Actions release workflow.

Prints two lines for GITHUB_OUTPUT:

    version=X.Y.Z
    publish=true|false

The workflow never commits back to main. A push to main publishes unless HEAD
already has a v* tag. A manual run always stays a dry run.

Usage: release_plan.py
Environment:
    EVENT_NAME   GitHub event name (push or workflow_dispatch)
    CARGO_TOML   Optional path to Cargo.toml (default: Cargo.toml)
"""

from __future__ import annotations

import os
import re
import subprocess
import sys
from pathlib import Path

VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z.-]+)?$")
STABLE_TAG_RE = re.compile(r"^v([0-9]+\.[0-9]+\.[0-9]+)$")
WORKSPACE_PACKAGE = "[workspace.package]"


def parse_semver(version: str) -> tuple[int, int, int, str | None]:
    if not VERSION_RE.match(version):
        raise ValueError(f"version must look like 1.2.3, got: {version}")
    core, _, pre = version.partition("-")
    major, minor, patch = (int(part) for part in core.split("."))
    return major, minor, patch, pre or None


def semver_key(version: str) -> tuple:
    """Sort key that follows SemVer precedence, including pre-releases."""
    major, minor, patch, pre = parse_semver(version)
    if pre is None:
        return (major, minor, patch, 1, ())
    identifiers: list[tuple[int, int, str]] = []
    for item in pre.split("."):
        if item.isdigit() and (item == "0" or not item.startswith("0")):
            identifiers.append((0, int(item), ""))
        else:
            identifiers.append((1, 0, item))
    return (major, minor, patch, 0, tuple(identifiers))


def bump_patch(stable: str) -> str:
    major, minor, patch, pre = parse_semver(stable)
    if pre is not None:
        raise ValueError(f"stable version expected, got: {stable}")
    return f"{major}.{minor}.{patch + 1}"


def read_cargo_version(path: Path) -> str:
    in_workspace_package = False
    fallback: str | None = None
    for raw in path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if line.startswith("[") and line.endswith("]"):
            in_workspace_package = line == WORKSPACE_PACKAGE
            continue
        match = re.match(r'^version\s*=\s*"([^"]+)"', line)
        if not match:
            continue
        if in_workspace_package:
            return match.group(1)
        if fallback is None:
            fallback = match.group(1)
    if fallback is None:
        raise ValueError(f"no version found in {path}")
    return fallback


def parse_ls_remote(output: str) -> dict[str, str]:
    """Map tag name to the commit it points at, peeling annotated tags."""
    tags: dict[str, str] = {}
    peeled: dict[str, str] = {}
    for raw in output.splitlines():
        line = raw.strip()
        if not line:
            continue
        sha, ref = line.split(None, 1)
        if not ref.startswith("refs/tags/"):
            continue
        name = ref[len("refs/tags/") :]
        if name.endswith("^{}"):
            peeled[name[:-3]] = sha
        else:
            tags[name] = sha
    tags.update(peeled)
    return tags


def list_remote_version_tags() -> dict[str, str]:
    result = subprocess.run(
        ["git", "ls-remote", "--tags", "origin", "refs/tags/v*"],
        check=True,
        capture_output=True,
        text=True,
    )
    return parse_ls_remote(result.stdout)


def head_sha() -> str:
    result = subprocess.run(
        ["git", "rev-parse", "HEAD"],
        check=True,
        capture_output=True,
        text=True,
    )
    return result.stdout.strip()


def next_unused_patch(latest_stable: str, existing: set[str]) -> str:
    version = bump_patch(latest_stable)
    while version in existing:
        version = bump_patch(version)
    return version


def choose_version(cargo_version: str, tags: dict[str, str]) -> str:
    parse_semver(cargo_version)
    version_tags = {name: sha for name, sha in tags.items() if name.startswith("v")}
    existing = {name[1:] for name in version_tags}
    stable = [
        match.group(1)
        for name in version_tags
        if (match := STABLE_TAG_RE.match(name))
    ]
    latest_stable = max(stable, key=semver_key) if stable else None

    if not version_tags:
        return cargo_version
    if (
        latest_stable is not None
        and semver_key(cargo_version) > semver_key(latest_stable)
        and cargo_version not in existing
    ):
        return cargo_version
    if latest_stable is None:
        if cargo_version not in existing:
            return cargo_version
        core = cargo_version.split("-", 1)[0]
        return next_unused_patch(core, existing)
    return next_unused_patch(latest_stable, existing)


def plan(
    cargo_version: str,
    tags: dict[str, str],
    current_head: str,
    event_name: str,
) -> tuple[str, bool]:
    version_tags = {
        name: sha for name, sha in tags.items() if name.startswith("v")
    }
    head_tags = [
        name[1:]
        for name, sha in version_tags.items()
        if sha == current_head and VERSION_RE.match(name[1:])
    ]
    head_tagged = any(sha == current_head for sha in version_tags.values())

    if head_tagged and head_tags:
        version = max(head_tags, key=semver_key)
    else:
        version = choose_version(cargo_version, tags)

    publish = event_name == "push" and not head_tagged
    return version, publish


def main() -> int:
    cargo_toml = Path(os.environ.get("CARGO_TOML", "Cargo.toml"))
    event_name = os.environ.get("EVENT_NAME") or os.environ.get("GITHUB_EVENT_NAME", "")
    try:
        cargo_version = read_cargo_version(cargo_toml)
        version, publish = plan(
            cargo_version,
            list_remote_version_tags(),
            head_sha(),
            event_name,
        )
    except (OSError, ValueError, subprocess.CalledProcessError) as err:
        print(err, file=sys.stderr)
        return 1

    print(f"version={version}")
    print(f"publish={'true' if publish else 'false'}")
    print(
        f"Cargo.toml {cargo_version}, release {version}, publish: {publish}",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
