#!/usr/bin/env python3
"""Checks that cargo-sources.json vendors the crates the Flatpak manifests
build: for each manifest here, the Cargo.lock of the commit its git source
pins, against the list beside it. The build is offline, so a crate the lock
has and the list doesn't stops it, and one of another checksum is refused.

    packaging/flatpak/check-sources.py          the manifests' pinned commits
    packaging/flatpak/check-sources.py REV      REV's lock instead (HEAD, a tag)

Run it after re-pinning the manifests at a release, with the list
regenerated from the tag's lock (`nix run .#update-cargo-sources`). Between
releases the manifests pin the last tag while the list follows the tree's
lock, so it fails then; `HEAD` checks the list against the tree.
"""

import json
import subprocess
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SOURCES = HERE / "cargo-sources.json"
CRATES = "https://static.crates.io/crates/"


def git(*args):
    return subprocess.run(
        ["git", "-C", str(ROOT), *args], capture_output=True, text=True
    )


def locked(rev):
    """The crates.io crates `rev`'s Cargo.lock locks: (name, version) to
    checksum. Exits if the lock can't be read or has a git dependency (the
    list would need a git source for it, which this doesn't check)."""
    shown = git("show", f"{rev}:Cargo.lock")
    if shown.returncode != 0:
        sys.exit(f"check-sources: no Cargo.lock at {rev} in this clone ({shown.stderr.strip()}); "
                 "git fetch --tags?")
    crates = {}
    for pkg in tomllib.loads(shown.stdout).get("package", []):
        source = pkg.get("source")
        if source is None:
            continue  # this repository's own crates
        if not source.startswith("registry+"):
            sys.exit(f"check-sources: {pkg['name']} {pkg['version']} at {rev} is from {source}")
        crates[(pkg["name"], pkg["version"])] = pkg["checksum"]
    return crates


def listed():
    """The crates cargo-sources.json vendors: (name, version) to the
    archive's sha256, with any entry that isn't one as an error."""
    crates, errors, sums, config = {}, [], {}, 0
    for entry in json.loads(SOURCES.read_text()):
        dest = entry.get("dest", "")
        if entry["type"] == "archive":
            url = entry["url"]
            name, _, file = url.removeprefix(CRATES).partition("/")
            version = file.removeprefix(f"{name}-").removesuffix(".crate")
            if not url.startswith(CRATES) or dest != f"cargo/vendor/{name}-{version}":
                errors.append(f"an archive not of a crate as the generator writes them: {url}")
                continue
            crates[(name, version)] = entry["sha256"]
        elif entry["type"] == "inline" and entry.get("dest-filename") == ".cargo-checksum.json":
            sums[dest] = json.loads(entry["contents"]).get("package")
        elif entry["type"] == "inline" and dest == "cargo" and entry.get("dest-filename") == "config":
            # The source replacement pointing cargo at the vendored crates.
            config += 1
            contents = entry.get("contents", "")
            if "replace-with" not in contents or "cargo/vendor" not in contents:
                errors.append("cargo/config doesn't point crates.io at cargo/vendor")
        else:
            errors.append(f"an entry this doesn't know: {json.dumps(entry)[:120]}")
    for (name, version), sha in crates.items():
        dest = f"cargo/vendor/{name}-{version}"
        if sums.get(dest) != sha:
            errors.append(f"{name} {version}: its .cargo-checksum.json doesn't give {sha}")
    # (Without it the offline build looks for crates.io: Astra's eighteenth
    # review, E3.)
    if config != 1:
        errors.append(f"{config} cargo/config source replacements, not one")
    return crates, errors


# Both apps' manifests: each must be here and build from cargo-sources.json
# (Astra's seventeenth review, the docs, 17-E6: one that didn't name it was
# skipped, and its pin never checked).
APPS = ["io.github.Go08er.GlazeMyNumbersBaby.json", "io.github.Go08er.DontGlazeMyNumbersBaby.json"]


def pins():
    """Each app's manifest and the commit its git source pins."""
    out = []
    for name in APPS:
        manifest = HERE / name
        if not manifest.exists():
            sys.exit(f"check-sources: {name} is missing")
        pinned = None
        for module in json.loads(manifest.read_text()).get("modules", []):
            sources = module.get("sources", [])
            commits = [s["commit"] for s in sources if isinstance(s, dict) and s.get("type") == "git"]
            if "cargo-sources.json" in sources:
                if len(commits) != 1:
                    sys.exit(f"check-sources: {name}: {len(commits)} git sources pinned")
                pinned = commits[0]
        if pinned is None:
            sys.exit(f"check-sources: {name} doesn't build from cargo-sources.json")
        out.append((name, pinned))
    return out


def main():
    crates, errors = listed()
    # Both manifests, whichever locks are checked (E3: a REV asked, HEAD or
    # a tag, skipped them).
    pinned = pins()
    revs = [(f"{rev} (asked)", rev) for rev in sys.argv[1:]] or [
        (f"{name}'s pin, {commit[:12]}", commit) for name, commit in pinned
    ]
    for what, rev in revs:
        lock = locked(rev)
        missing = sorted(k for k in lock.keys() - crates.keys())
        extra = sorted(k for k in crates.keys() - lock.keys())
        other = sorted(k for k in lock.keys() & crates.keys() if lock[k] != crates[k])
        for name, version in missing:
            errors.append(f"{what}: {name} {version} is locked and not listed")
        for name, version in extra:
            errors.append(f"{what}: {name} {version} is listed and not locked")
        for name, version in other:
            errors.append(f"{what}: {name} {version}: the list's checksum isn't the lock's")
        if not (missing or extra or other):
            print(f"check-sources: {what}: the {len(lock)} crates locked are the {len(crates)} listed")
        else:
            print(
                f"check-sources: {what}: {len(lock)} crates locked, {len(crates)} listed: "
                f"{len(missing)} not listed, {len(extra)} not locked, {len(other)} of another checksum",
                file=sys.stderr,
            )
    if errors:
        shown = errors[:40] + ([f"… and {len(errors) - 40} more"] if len(errors) > 40 else [])
        sys.exit("check-sources:\n  " + "\n  ".join(shown))


main()
