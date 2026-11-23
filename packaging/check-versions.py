#!/usr/bin/env python3
"""Fails if any packaging's version differs from the workspace's.

The workspace's version (`[workspace.package]` in Cargo.toml) is GMNB's and
DGMNB's. The release steps bump it, and with it, each by hand: Arch's
`pkgver`, Fedora's `Version:`, Debian's newest changelog entry, and the
newest `<release>` of both apps' metainfo; every member crate takes the
workspace's (`version.workspace = true`). Nix reads the workspace's itself.
(Astra's seventeenth review, the docs and packaging: 0.4's bump had them
fetch 0.3.0's tarball, and Debian say 0.3.0-1.)

`check-versions.py`: run from anywhere; nothing is changed.
"""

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
