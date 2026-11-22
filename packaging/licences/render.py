#!/usr/bin/env python3
"""Write THIRD-PARTY-LICENSES.txt from cargo-about's JSON (see generate.sh)."""

import json
import re
import sys
import textwrap
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = ROOT / "packaging/licences"

# Code kept in this repository rather than taken from crates.io.
VENDORED = [
    (
        "CORE-MATH: correctly rounded maths functions, used by Graphing",
        ["crates/crmath/vendor/COPYRIGHT", "crates/crmath/vendor/LICENSE"],
    ),
    (
        "smithay-clipboard: DGMNB's Wayland clipboard code is adapted from it",
        ["apps/dgmnb/assets/LICENSE-smithay-clipboard.txt"],
    ),
]

# Crates published without licence files (cargo-about falls back to a
# template), with their notices in supplements/ and the versions those were
# checked against. Any other such crate, or a new version, stops the script
# until a supplement is written or checked again.
SUPPLEMENTS = {
    "accesskit.txt": {
        "accesskit": "0.25.2",
        "accesskit_atspi_common": "0.21.1",
        "accesskit_consumer": "0.39.2",
        "accesskit_unix": "0.24.1",
        "accesskit_winit": "0.34.2",
    },
    "luau.txt": {
        "mlua-sys": "0.13.0",
        "luau0-src": "0.22.0+luau740",
    },
    "wasmtime.txt": {
        "cranelift-assembler-x64": "0.123.20",
        "cranelift-bitset": "0.123.20",
        "pulley-interpreter": "36.0.20",
        "pulley-macros": "36.0.20",
        "wasm-encoder": "0.236.1",
        "wasmparser": "0.236.1",
        "wasmprinter": "0.236.1",
        "wasmtime-internal-asm-macros": "36.0.20",
        "wasmtime-internal-jit-icache-coherence": "36.0.20",
        "wasmtime-internal-math": "36.0.20",
        "wasmtime-internal-slab": "36.0.20",
        "wasmtime-internal-versioned-export-macros": "36.0.20",
    },
}

# Build dependencies whose code is compiled into a program. cargo-about
# leaves build dependencies out (about.toml), so their notices are in
# supplements too, and their versions are checked against Cargo.lock.
COMPILED_IN = {"luau0-src"}

# Licence files cargo-about doesn't pick up, reproduced whole. It takes one
# text for each licence a crate is under, from the files at the crate's top;
# these are the notices beside those or deeper in, mostly for code a crate
# carries from elsewhere. (unread_notices() finds any not listed.)
EXTRA_FILES = {
    # ring's LICENSE points at LICENSE-BoringSSL, which also carries notices
    # for BoringSSL's support code; fiat-crypto's field arithmetic and a copy
    # of once_cell have their own.
    "ring": [
        "LICENSE",
        "LICENSE-BoringSSL",
        "third_party/fiat/LICENSE",
        "src/polyfill/once_cell/LICENSE-MIT",
    ],
    # Tables generated from the Unicode Character Database.
    "regex-syntax": ["src/unicode_tables/LICENSE-UNICODE"],
    # A copy of the spin crate's Once.
    "tracing-core": ["src/spin/LICENSE"],
    # Code from futures and Tokio, and from Rust's standard library.
    "atomic-waker": ["LICENSE-THIRD-PARTY"],
    "futures-lite": ["LICENSE-THIRD-PARTY"],
    "parking": ["LICENSE-THIRD-PARTY"],
    # Copyright lines the licence texts taken leave out.
    "siphasher": ["COPYING"],
    "unicode-bidi": ["COPYRIGHT", "AUTHORS"],
    # The protocol descriptions DGMNB's Wayland bindings are generated from:
    # the core set's notice, and Plasma's, whose blur protocol (winit asks
    # KWin to blur behind a window with it) is under LGPL-2.1-or-later.
    "wayland-protocols": ["protocols/COPYING"],
    "wayland-protocols-plasma": [
        "plasma-wayland-protocols/COPYING.LIB",
        "plasma-wayland-protocols/src/protocols/blur.xml",
    ],
}

# Files named like licences or notices that aren't reproduced, each read:
# they say which licences a crate offers (and those texts are reproduced),
# or credit contributors with no copyright line the texts leave out. By
# path in the crate, then the crates.
NOT_NOTICES = {
    "COPYING": ["aho-corasick", "bstr", "byteorder", "memchr", "symbolic_expressions", "termcolor"],
    # gtk-rs's say "copyrights … are retained by their contributors".
    "COPYRIGHT": [
        "cairo-rs", "gdk-pixbuf", "gdk4", "gio", "glib", "glib-macros", "graphene-rs", "gsk4",
        "gtk4", "gtk4-macros", "linux-raw-sys", "pango", "pangocairo", "rustix",
    ],
    "AUTHORS": ["raw-cpuid"],
    # The licences of Plasma's other protocols, which DGMNB doesn't use, and
    # LGPL-2.1-or-later again (as COPYING.LIB).
    **{
        f"plasma-wayland-protocols/LICENSES/{f}.txt": ["wayland-protocols-plasma"]
        for f in ["BSD-3-Clause", "CC0-1.0", "LGPL-2.1-or-later", "MIT", "MIT-CMU"]
    },
}

# The names unread_notices() looks for, anywhere in a crate.
NOTICE = re.compile(r"(un)?licen[cs]e|copying|copyright|notice|authors|patents", re.I)

RULE = "-" * 72
HEADER = """\
Third-party licences
====================

GMNB, DGMNB and gmnb-launcher are MIT licensed (LICENSE). They also contain
code by others, under the licences below: first the code kept in this
repository, then the Rust crates the programs are built from. The crates are
the dependency graph of all three programs together, at the versions in
Cargo.lock; each program contains a subset, and the procedural-macro crates
only run while building. The fonts' licences (SIL Open Font License 1.1) are
separate files.

Generated by packaging/licences/generate.sh, with cargo-about; don't edit.
"""


def clean(text):
    lines = text.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    # (Tabs as spaces: DGMNB's licence viewer has no tab stops.)
    return "\n".join(line.expandtabs().rstrip() for line in lines).strip("\n") + "\n"


def used_by(crates):
    return textwrap.fill(
        ", ".join(sorted(crates)),
        72,
        initial_indent="Used by: ",
        subsequent_indent="  ",
        break_on_hyphens=False,
        break_long_words=False,
    )


def section(title, body):
    return f"{RULE}\n{title}\n\n{clean(body)}"


def ids(expression):
    """The licences an SPDX expression names, lowercased, letters and
    digits only ("Apache-2.0 WITH LLVM-exception" is one)."""
    parts = re.split(r"\s+(?:OR|AND)\s+|[()]", expression)
    return {re.sub(r"[^a-z0-9]", "", p.lower()) for p in parts if p.strip()}


def words(text):
    return " ".join(text.split())


def unread_notices(data, written):
    """Files in the crates named like licences or notices (anywhere in a
    crate, as fiat-crypto's is in ring's third_party/) whose text isn't in
    what render.py writes and that neither list names. A licence at a
    crate's top that it offers as a choice cargo-about didn't take
    (LICENSE-APACHE beside the MIT one) is the one kind not needed."""
    written = words(written)
    unread = []
    for c in data["crates"]:
        pkg = c["package"]
        if not pkg["source"]:
            continue
        root = Path(pkg["manifest_path"]).parent
        offered = ids(c["license"]) if " OR " in c["license"] else set()
        for path in sorted(root.rglob("*")):
            rel = path.relative_to(root).as_posix()
            if not path.is_file() or not any(NOTICE.match(p) for p in rel.split("/")):
                continue
            if pkg["name"] in NOT_NOTICES.get(rel, []):
                continue
            kind = re.sub(r"^(un)?licen[cs]e|\.(md|txt)$", "", rel.lower())
            kind = "unlicense" if rel.lower().startswith("unlicense") else re.sub(r"[^a-z0-9]", "", kind)
            if "/" not in rel and any(i.startswith(kind) for i in offered):
                continue
            if words(path.read_text(errors="replace")) in written:
                continue
            unread.append(f"{pkg['name']} {pkg['version']}: {rel}")
    return unread


def main():
    data = json.load(open(sys.argv[1]))
    pkgs = {
        c["package"]["name"]: c["package"]
        for c in data["crates"]
        if c["package"]["source"]
    }
    groups, fallback = {}, {}
    for lic in data["licenses"]:
        users = [u["crate"] for u in lic["used_by"] if u["crate"]["source"]]
        if not users:
            continue  # this repository's own crates
        if not lic.get("source_path"):
            fallback.update((u["name"], u["version"]) for u in users)
            continue
        # The same licence, wrapped or indented differently, is one group.
        g = groups.setdefault(
            " ".join(lic["text"].split()),
            {"name": lic["name"], "id": lic["id"], "text": lic["text"], "crates": set()},
        )
        g["crates"].update(f"{u['name']} {u['version']}" for u in users)

    errors = []
    checked = {n: (f, v) for f, cs in SUPPLEMENTS.items() for n, v in cs.items()}
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text())
    locked = {}
    for pkg in lock["package"]:
        locked.setdefault(pkg["name"], []).append(pkg["version"])
    for name in sorted(COMPILED_IN):
        versions = locked.get(name, [])
        if not versions:
            errors.append(f"{name}: no longer a dependency; drop it from COMPILED_IN")
        elif versions != [checked[name][1]]:
            errors.append(
                f"{name} is now {', '.join(versions)}: recheck supplements/{checked[name][0]}"
            )
    for name, version in sorted(fallback.items()):
        if name not in checked:
            errors.append(f"{name} {version}: no licence file; add a supplement")
        elif checked[name][1] != version:
            errors.append(
                f"{name} is now {version}: recheck supplements/{checked[name][0]}"
            )
    for name in sorted(checked.keys() - fallback.keys() - COMPILED_IN):
        errors.append(f"{name}: no longer needs supplements/{checked[name][0]}")
    for name in sorted(EXTRA_FILES.keys() - pkgs.keys()):
        errors.append(f"{name}: no longer a dependency; drop it from EXTRA_FILES")
    for name, files in EXTRA_FILES.items():
        for f in files:
            if name in pkgs and not (Path(pkgs[name]["manifest_path"]).parent / f).is_file():
                errors.append(f"{name} {pkgs[name]['version']}: no {f}; recheck EXTRA_FILES")
    if not any(g["id"] == "Apache-2.0" for g in groups.values()):
        errors.append("supplements/accesskit.txt refers to an Apache-2.0 text")
    if errors:
        sys.exit("render.py: " + "\n  ".join(errors))

    out = [HEADER, "\n" + "=" * 72 + "\nCode kept in this repository\n" + "=" * 72 + "\n"]
    for title, files in VENDORED:
        out.append(section(title, "\n".join((ROOT / f).read_text() for f in files)))
    out.append("\n" + "=" * 72 + "\nRust crates\n" + "=" * 72 + "\n")
    for g in sorted(groups.values(), key=lambda g: (g["id"], min(g["crates"]))):
        out.append(section(f"{g['name']}\n{used_by(g['crates'])}", g["text"]))
    for name, files in EXTRA_FILES.items():
        pkg = pkgs[name]
        src = Path(pkg["manifest_path"]).parent
        body = "\n".join(f"{f}:\n\n{clean((src / f).read_text())}" for f in files)
        listed = ", ".join(files[:-1]) + " and " + files[-1] if len(files) > 1 else files[0]
        title = f"{name} {pkg['version']}: its {listed} {'files' if len(files) > 1 else 'file'}, whole"
        out.append(section(title, body))
    for f, crates in SUPPLEMENTS.items():
        names = [f"{n} {v}" for n, v in crates.items()]
        out.append(section(used_by(names), (HERE / "supplements" / f).read_text()))
    written = "\n".join(out)
    unread = unread_notices(data, written)
    if unread:
        sys.exit(
            "render.py: not reproduced (read each, then add it to EXTRA_FILES or NOT_NOTICES):\n  "
            + "\n  ".join(unread)
        )
    sys.stdout.write(written)


main()
