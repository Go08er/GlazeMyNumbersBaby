#!/usr/bin/env python3
"""Fails if the release being tagged isn't dated, as each packaging dates it.

Run by the Packages workflow on a tag, beside check-versions.py (which holds
every version to the workspace's). The newest `<release>` of both apps'
metainfo (AppStream lists them newest first) has a date, a day of the
calendar no later than today (UTC), and a type that is a release's: none
(AppStream's default, stable) or "stable", not "development" or
"snapshot". The newest entry of Fedora's `%changelog` is the workspace's
version, and dated: a day of the calendar no later than today, its weekday
that day's. (Astra's nineteenth review, E5: the workflow looked for
`type="development"` anywhere and nothing more, so a newest release with no
date, or one of another version in Fedora's changelog, was released.)
Debian's newest entry is the workflow's own check (not UNRELEASED).

`check-dated.py`: run from anywhere; nothing is changed.
"""

import datetime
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

# Fedora's changelog line: "* Fri Nov 13 2026 Name <mail> - 0.3.0-1".
CHANGELOG = re.compile(
    r"^\* (?P<weekday>\w{3}) (?P<month>\w{3}) (?P<day>\d{1,2}) (?P<year>\d{4}) .*? - (?P<evr>\S+)\s*$"
)


def day(text, what, errors):
    """`text` as a day of the calendar no later than today, or an error."""
    try:
        when = datetime.date.fromisoformat(text)
    except (TypeError, ValueError):
        errors.append(f"{what}: {text!r} isn't a date (YYYY-MM-DD)")
        return None
    if when > datetime.datetime.now(datetime.timezone.utc).date():
        errors.append(f"{what}: dated {when}, after today")
    return when


def main():
    want = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    errors = []
    for name in METAINFO:
        path = Path("packaging") / name
        try:
            root = ET.parse(ROOT / path).getroot()
        except (OSError, ET.ParseError) as e:
            errors.append(f"{path}: {e}")
            continue
        releases = root.find("releases")
        newest = releases.find("release") if releases is not None else None
        if newest is None:
            errors.append(f"{path}: no release")
            continue
        what = f"{path}'s newest release ({newest.get('version')})"
        if newest.get("type", "stable") != "stable":
            errors.append(f"{what}: its type is {newest.get('type')!r}, not a release's")
        day(newest.get("date"), what, errors)
    spec = (ROOT / "packaging/fedora/gmnb.spec").read_text().splitlines()
    entries = [line for line in spec[spec.index("%changelog") + 1 :] if line.startswith("*")] if "%changelog" in spec else []
    if not entries:
        errors.append("packaging/fedora/gmnb.spec: no %changelog entry")
    else:
        what = "packaging/fedora/gmnb.spec's newest %changelog entry"
        m = CHANGELOG.match(entries[0])
        if not m:
            errors.append(f"{what}: {entries[0]!r} isn't one rpm reads")
        else:
            version = m["evr"].split(":")[-1].rsplit("-", 1)[0]
            if version != want:
                errors.append(f"{what} is {version}, the workspace {want}")
            try:
                when = datetime.datetime.strptime(f"{m['year']} {m['month']} {m['day']}", "%Y %b %d").date()
            except ValueError:
                errors.append(f"{what}: {m['month']} {m['day']} {m['year']} isn't a date")
            else:
                if day(when.isoformat(), what, errors) and when.strftime("%a") != m["weekday"]:
                    errors.append(f"{what}: {when} was a {when.strftime('%a')}, not a {m['weekday']}")
    for e in errors:
        print(f"check-dated: {e}", file=sys.stderr)
    if errors:
        sys.exit(1)
    print(f"check-dated: {want} is dated in both metainfo files and Fedora's %changelog")


if __name__ == "__main__":
    main()
