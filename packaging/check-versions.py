#!/usr/bin/env python3
"""Fails if any packaging's version differs from the workspace's.

The workspace's version (`[workspace.package]` in Cargo.toml) is GMNB's and
DGMNB's. The release steps bump it, and with it, each by hand: Arch's
`pkgver`, Fedora's `Version:`, Debian's newest changelog entry, the
newest `<release>` of both apps' metainfo, the tag each Flatpak manifest
builds (`"tag": "v<version>"`), and the tag both apps' metainfo screenshots
are fetched from; every member crate takes the workspace's
(`version.workspace = true`). Nix reads the workspace's itself. (Astra's
seventeenth review, the docs and packaging: 0.4's bump had them fetch
0.3.0's tarball, and Debian say 0.3.0-1. The Flatpak tags and the
screenshots: docs/directions.md, section 12.13.)

`check-versions.py`: run from anywhere; nothing is changed.
"""

import json
import re
import sys
import tomllib
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


METAINFO = [
    "io.github.Go08er.GlazeMyNumbersBaby.metainfo.xml",
    "io.github.Go08er.DontGlazeMyNumbersBaby.metainfo.xml",
]

# The metainfo whose screenshots are fetched from the release's own tag:
# both apps'. (DGMNB's named v0.2.0 on 0.3.0, its pictures not taken again;
# from 0.4.0 they name the release's tag, which holds the same pictures.)
SCREENSHOTS = METAINFO

# Where the project's sources are: a Flatpak manifest builds them from a
# tag of this repository, and the screenshots are fetched from one.
REPO = "github.com/Go08er/GlazeMyNumbersBaby"
SCREENSHOT = re.compile(r"^https://raw\.githubusercontent\.com/Go08er/GlazeMyNumbersBaby/([^/]+)/")


def git_sources(node):
    """Every source of a Flatpak manifest (a module's, a nested module's)
    that is a git checkout of this repository."""
    todo = [node]  # what is left to look at, the next one last
    while todo:
        node = todo.pop()
        if isinstance(node, dict):
            if node.get("type") == "git" and REPO in str(node.get("url", "")):
                yield node
            node = list(node.values())
        if isinstance(node, list):
            todo += reversed(node)


def first(pattern, path, what):
    text = (ROOT / path).read_text()
    found = re.search(pattern, text, re.MULTILINE)
    if not found:
        sys.exit(f"check-versions: {path}: no {what}")
    return found.group(1)


def main():
    cargo = tomllib.loads((ROOT / "Cargo.toml").read_text())
    want = cargo["workspace"]["package"]["version"]
    found = [
        ("packaging/arch/PKGBUILD pkgver", first(r"^pkgver=(\S+)$", "packaging/arch/PKGBUILD", "pkgver")),
        (
            "packaging/fedora/gmnb.spec Version",
            first(r"^Version:\s+(\S+)$", "packaging/fedora/gmnb.spec", "Version"),
        ),
        (
            "packaging/debian/changelog's newest entry",
            first(r"^\S+ \(([^)-]+)(?:-[^)]*)?\)", "packaging/debian/changelog", "entry"),
        ),
    ]
    # Both apps' metainfo, each read as XML: its newest release is the first
    # of its <releases> (AppStream lists them newest first), not the first
    # text that looks like one, which a release commented out was (Astra's
    # eighteenth review, E4); and a file missing is an error, not skipped.
    for name in METAINFO:
        path = Path("packaging") / name
        if not (ROOT / path).is_file():
            sys.exit(f"check-versions: {path} is missing")
        try:
            root = ET.parse(ROOT / path).getroot()
        except ET.ParseError as e:
            sys.exit(f"check-versions: {path}: {e}")
        releases = root.find("releases")
        newest = releases.find("release") if releases is not None else None
        if newest is None or not newest.get("version"):
            sys.exit(f"check-versions: {path}: no release")
        found.append((f"{path}'s newest release", newest.get("version")))
        if name in SCREENSHOTS:
            images = [i.text or "" for i in root.iter("image") if i.get("type") != "thumbnail"]
            if not images:
                sys.exit(f"check-versions: {path}: no screenshot")
            for url in images:
                tag = SCREENSHOT.match(url.strip())
                # (The tag's `v`, then the version; a URL of no tag, or of
                # a branch, is wrong too.)
                version = tag.group(1).removeprefix("v") if tag and tag.group(1).startswith("v") else url
                found.append((f"{path}'s screenshot {url.strip()}", version))
    # Each Flatpak manifest builds the release's tag of this repository.
    manifests = sorted(
        p for p in (ROOT / "packaging/flatpak").glob("*.json") if p.name != "cargo-sources.json"
    )
    if not manifests:
        sys.exit("check-versions: packaging/flatpak: no manifest")
    for manifest in manifests:
        path = manifest.relative_to(ROOT)
        try:
            sources = list(git_sources(json.loads(manifest.read_text())))
        except json.JSONDecodeError as e:
            sys.exit(f"check-versions: {path}: {e}")
        if not sources:
            sys.exit(f"check-versions: {path}: no git source of {REPO}")
        for source in sources:
            tag = str(source.get("tag", ""))
            # (The tag is `v` and the version: one without the `v`, such as
            # "0.4.0", is wrong however its version reads.)
            version = tag.removeprefix("v") if tag.startswith("v") else f"{tag or '(none)'}, not v{want}"
            found.append((f"{path}'s tag {tag or '(none)'}", version))
    for member in cargo["workspace"]["members"]:
        manifest = tomllib.loads((ROOT / member / "Cargo.toml").read_text())
        version = manifest["package"].get("version")
        if version != {"workspace": True}:
            found.append((f"{member}/Cargo.toml", str(version)))
    wrong = [(what, v) for what, v in found if v != want]
    for what, v in wrong:
        print(f"check-versions: {what} is {v}, the workspace {want}", file=sys.stderr)
    if wrong:
        sys.exit(1)
    print(f"check-versions: {len(found)} versions, each the workspace's {want}")


if __name__ == "__main__":
    main()
