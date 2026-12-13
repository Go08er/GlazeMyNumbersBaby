#!/usr/bin/env python3
"""Write THIRD-PARTY-LICENSES.txt from cargo-about's JSON (see generate.sh)."""

import json
import re
import subprocess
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

# Crates published without licence files, or with ones cargo-about can't
# read (it falls back to a template), with their notices in supplements/ and
# the versions those were checked against. Any other such crate, or a new version, stops the script
# until a supplement is written or checked again.
SUPPLEMENTS = {
    "accesskit.txt": {
        "accesskit": "0.25.2",
        "accesskit_atspi_common": "0.21.2",
        "accesskit_consumer": "0.39.3",
        "accesskit_unix": "0.24.2",
        "accesskit_winit": "0.34.3",
    },
    "aws-lc.txt": {
        "aws-lc-rs": "1.19.0",
        "aws-lc-sys": "0.47.0",
    },
    "luau.txt": {
        "mlua-sys": "0.14.0",
        "luau0-src": "0.24.1+luau748",
    },
    "wasmtime.txt": {
        "cranelift-assembler-x64": "0.123.24",
        "cranelift-bitset": "0.123.24",
        "pulley-interpreter": "36.0.24",
        "pulley-macros": "36.0.24",
        "wasm-encoder": "0.236.1",
        "wasmparser": "0.236.1",
        "wasmprinter": "0.236.1",
        "wasmtime-internal-asm-macros": "36.0.24",
        "wasmtime-internal-jit-icache-coherence": "36.0.24",
        "wasmtime-internal-math": "36.0.24",
        "wasmtime-internal-slab": "36.0.24",
        "wasmtime-internal-versioned-export-macros": "36.0.24",
    },
}

# Build dependencies whose code is compiled into a program. cargo-about
# leaves build dependencies out (about.toml), so their notices are in
# supplements too, and their versions are checked against Cargo.lock; their
# sources are read for copyright lines as the others' are (compiled_in():
# Astra's twentieth review, Luau's lua.h, its MIT notice of Roblox and of
# Lua.org, PUC-Rio, other years than its LICENSE's, was left out).
COMPILED_IN = {"luau0-src"}

# Licence files cargo-about doesn't pick up, reproduced whole. It takes one
# text for each licence a crate is under, from the files at the crate's top;
# these are the notices beside those or deeper in, mostly for code a crate
# carries from elsewhere. (unread_notices() finds any not listed.)
EXTRA_FILES = {
    # AWS-LC, rustls' cryptography (supplements/aws-lc.txt): its LICENSE
    # files, which hold the licences' texts and what each part is under.
    # (fiat-crypto's, beside them, cargo-about takes as aws-lc-sys's MIT.)
    "aws-lc-rs": ["LICENSE"],
    "aws-lc-sys": ["LICENSE"],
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

# Copyright lines in a crate's source files whose text, years and terms with
# it, the texts written here for that crate don't hold (Astra's seventeenth
# review, packaging, 17-E3: ring's limb.rs, by David Judd, and debug.rs, by
# Trent Clarke, were left out; her nineteenth, E1: a line was left out if
# its holder's name was there, whatever its years). Each one found is in source-notices.txt, read, and written out
# under its crate; render.py stops on one that isn't listed there, and on
# one listed that is gone. The files are the crate's sources but for its
# tests, benches, examples and those of systems and processors the programs
# aren't built for (they are built for Linux on x86-64 and AArch64: `x86`
# is 32-bit x86, not x86_64 or s2n-bignum's x86_att), and
# perlasm scripts (AWS-LC's: what they make is pregenerated beside them).
SOURCE_NOTICES = HERE / "source-notices.txt"
SOURCE_FILE = re.compile(r"\.(rs|c|h|cc|cpp|hpp|inc|S|asm)$")
NOT_BUILT = re.compile(
    r"(^|/)(tests?|benches|examples|fuzz|testdata|test_data)/"
    r"|(^|[/_.-])(windows|win32|win32n|win64|nasm|macos|macosx|darwin|apple|ios|ios32|ios64|android"
    r"|wasi|redox|fuchsia|haiku|solaris|illumos|netbsd|openbsd|freebsd|dragonfly|emscripten"
    r"|linux32|armv4|armv7|x86(?!_64|_att)|i686|ppc|ppc64le|s390x|mips|riscv64|loongarch64)([/_.-]|$)",
    re.I,
)
COPYRIGHT_LINE = re.compile(r"copyright\b|\(c\)\s*\d|©", re.I)

# The Wayland protocols DGMNB's bindings are generated from and use, whose
# <copyright> blocks are written out under their crate (17-E3: the
# fractional-scale protocol's, © 2022 Kenny Levinsen, was left out):
# found from what the crates that speak Wayland for DGMNB name of them
# (USERS), the protocols those need, and the core protocol, and checked
# against this list (render.py stops on any difference). Plasma's blur.xml
# is written out whole (EXTRA_FILES).
WAYLAND_USERS = ["winit", "smithay-client-toolkit", "softbuffer"]
PROTOCOLS = {
    "wayland-client": ["wayland.xml"],
    "wayland-protocols": [
        "protocols/stable/linux-dmabuf/linux-dmabuf-v1.xml",
        "protocols/stable/tablet/tablet-v2.xml",
        "protocols/stable/viewporter/viewporter.xml",
        "protocols/stable/xdg-shell/xdg-shell.xml",
        "protocols/staging/cursor-shape/cursor-shape-v1.xml",
        "protocols/staging/ext-session-lock/ext-session-lock-v1.xml",
        "protocols/staging/fractional-scale/fractional-scale-v1.xml",
        "protocols/staging/xdg-activation/xdg-activation-v1.xml",
        "protocols/unstable/pointer-constraints/pointer-constraints-unstable-v1.xml",
        "protocols/unstable/primary-selection/primary-selection-unstable-v1.xml",
        "protocols/unstable/relative-pointer/relative-pointer-unstable-v1.xml",
        "protocols/unstable/text-input/text-input-unstable-v3.xml",
        "protocols/unstable/xdg-decoration/xdg-decoration-unstable-v1.xml",
        "protocols/unstable/xdg-output/xdg-output-unstable-v1.xml",
    ],
    "wayland-protocols-wlr": ["wlr-protocols/unstable/wlr-layer-shell-unstable-v1.xml"],
}

# The names unread_notices() looks for, anywhere in a crate.
NOTICE = re.compile(r"(un)?licen[cs]e|copying|copyright|notice|authors|patents", re.I)

RULE = "-" * 72
HEADER = """\
Third-party licences
====================

GMNB and DGMNB are MIT licensed (LICENSE). They also contain
code by others, under the licences below: first the code kept in this
repository, then the Rust crates the programs are built from. The crates are
the dependency graph of both programs together, at the versions in
Cargo.lock; each program contains a subset, and the procedural-macro crates
only run while building. The fonts' licences (SIL Open Font License 1.1) are
separate files.

DGMNB includes code generated from `blur.xml` (wayland-protocols-plasma,
LGPL-2.1-or-later, © KDE). The complete corresponding source of GMNB and
DGMNB, that file and the build scripts included, is at
https://github.com/Go08er/GlazeMyNumbersBaby. For at least three years after
each release, the same source is also available on request by opening an
issue there.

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
    crate, as fiat-crypto's is in aws-lc-sys's aws-lc/third_party/) whose text isn't in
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


def doc(s, mark):
    """`s`, a comment opened by `mark` (`//` or `/*`), is documentation:
    `///` or `/**` and then not the same again (`////`, `/***` and `/**/`
    are plain, as Rust has them), or `//!` or `/*!`."""
    rest = s[len(mark):]
    if rest.startswith("!"):
        return True
    one = mark[-1]
    return rest.startswith(one) and not rest.startswith(one + one) and not rest.startswith("*/")


def notice_blocks(text):
    """The notice blocks of a source file: each run of plain `//` comment
    lines (not `///` or `//!`, which are a crate's own documentation), runs
    a single blank line apart taken as one, and each `/* */` comment on its
    own (not `/**` or `/*!`; `////` and a banner of `/***` are plain, as Rust
    has them, and C's: Astra's twentieth review, Luau's lua.h, whose notice
    is in one, was missed): libm's notice is one, between its origin and
    its method, each a comment of its own; with the comment marks taken
    off, and each with its lines as they are in the file. Anywhere in the
    file (Astra's eighteenth review, E1: the first 80 lines were read, a
    line at a time, and winit's and cursor-icon's W3C notices were cut or
    missed)."""
    blocks, cur, raw, blank, in_c = [], [], [], 0, False
    def done():
        nonlocal cur, raw
        if cur:
            while cur and not cur[-1].strip():
                cur.pop()
                raw.pop()
            blocks.append(("\n".join(cur).strip("\n"), list(raw)))
        cur, raw = [], []
    for line in text.splitlines():
        s = line.strip()
        plain = None
        closed = False
        if in_c:
            plain = s
            if "*/" in s:
                in_c, closed = False, True
        elif s.startswith("/*") and not doc(s, "/*"):
            done()
            plain = s
            in_c = "*/" not in s[2:]
            closed = not in_c
        elif s.startswith("//") and not doc(s, "//"):
            plain = s
        if plain is None:
            if not s and cur and blank == 0:
                blank = 1
                cur.append("")
                raw.append(line)
                continue
            done()
            blank = 0
            continue
        blank = 0
        body = re.sub(r"^(//+|/\*+|\*+(?!/))\s?", "", plain)
        body = re.sub(r"\s*\*+/\s*$", "", body).rstrip()
        cur.append(body)
        raw.append(line)
        if closed:
            done()
    done()
    return blocks


def source_notices(pkgs, texts):
    """Each crate's copyright lines (in its sources, SOURCE_FILE and not
    NOT_BUILT) whose holder isn't in `texts[name]`, what is written for it,
    and the notice blocks they are in. Every version of a crate in the graph
    is read (Astra's eighteenth review, E5: by name, the last one alone)."""
    found, blocks = {}, {}
    for key, pkg in sorted(pkgs.items()):
        name = pkg["name"]
        root = Path(pkg["manifest_path"]).parent
        known = words(texts.get(name, "")).lower()
        lines = found.setdefault(name, {})
        held = blocks.setdefault(key, {})
        for path in sorted(root.rglob("*")):
            rel = path.relative_to(root).as_posix()
            if not path.is_file() or not SOURCE_FILE.search(rel) or NOT_BUILT.search(rel):
                continue
            for block, raw in notice_blocks(path.read_text(errors="replace")):
                new = []
                for text in raw:
                    if not COPYRIGHT_LINE.search(text) or not re.search(r"\d{4}", text):
                        continue
                    line = re.sub(r"^[\s/*#;!@-]*", "", text).rstrip("*/ ").strip()
                    if not line or len(line) > 160:
                        continue
                    # (Left out only if its very text is there, years and
                    # terms with it: Astra's nineteenth review, E1, its
                    # holder's name there, lewton's 2019 est31 line and
                    # tiny-skia's 2018 Google one were left out.)
                    if words(line).lower() in known:
                        continue
                    new.append(line)
                for line in new:
                    lines.setdefault(line, rel)
                if new and block not in held:
                    held[block] = rel
        if not lines:
            del found[name]
        if not held:
            del blocks[key]
    return found, blocks


def protocol_modules(root):
    """A protocols crate's modules (its src's `pub mod` paths) and, for each
    protocol it generates, the module, the XML and the modules it needs."""
    out = []
    for f in sorted((root / "src").glob("*.rs")):
        stack, depth, prev = [] if f.stem == "lib" else [f.stem], 0, ""
        opened = []
        for line in f.read_text().splitlines():
            m = re.match(r"\s*pub mod (\w+)\s*\{", line)
            if m:
                stack.append(m.group(1))
                opened.append(depth)
            depth += line.count("{") - line.count("}")
            while opened and depth <= opened[-1]:
                opened.pop()
                stack.pop()
            x = re.search(r'wayland_protocol!\(\s*"\./([^"]+\.xml)"', line)
            if x:
                out.append(("::".join(stack), x.group(1), []))
            elif re.search(r'"\./[^"]+\.xml"', line) and "wayland_protocol" in prev:
                out.append(("::".join(stack), re.search(r'"\./([^"]+\.xml)"', line).group(1), []))
            for dep in re.findall(r"crate::([\w:]+)", line):
                if out and out[-1][0] == "::".join(stack):
                    out[-1][2].append(dep)
            prev = line
    return out


def used_protocols(pkgs, workspace):
    """The XMLs of each protocols crate that the Wayland users name (and
    what those need), and the core protocol."""
    roots = {n: Path(p["manifest_path"]).parent for n, p in pkgs.items()}
    named = set()
    sources = [roots[u] / "src" for u in WAYLAND_USERS if u in roots] + [workspace / "apps/dgmnb/src"]
    for src in sources:
        for f in src.rglob("*.rs"):
            for crate, path in re.findall(r"protocols(_wlr|_plasma|_misc)?::((?:[a-z_0-9]+::)*[a-z_0-9]+)", f.read_text(errors="replace")):
                named.add((f"wayland-protocols{crate.replace('_', '-')}", path))
    used = {"wayland-client": {"wayland.xml"}}
    for crate in ["wayland-protocols", "wayland-protocols-wlr", "wayland-protocols-misc"]:
        if crate not in roots:
            continue
        modules = protocol_modules(roots[crate])
        wanted = {p for c, p in named if c == crate}
        picked = {xml for mod, xml, _ in modules
                  if any(mod == w or mod.startswith(w + "::") or w.startswith(mod + "::") for w in wanted)}
        # (And what those need, as the macro's list names them.)
        more = True
        while more:
            more = False
            for mod, xml, deps in modules:
                if xml in picked:
                    for d in deps:
                        for m2, x2, _ in modules:
                            if (m2 == d or m2.startswith(d + "::")) and x2 not in picked:
                                picked.add(x2)
                                more = True
        if picked:
            used[crate] = picked
    return used


def copyright_block(path):
    m = re.search(r"<copyright>(.*?)</copyright>", path.read_text(), re.S)
    return textwrap.dedent(m.group(1)).strip("\n") if m else None


def compiled_in():
    """The COMPILED_IN crates, every version cargo has of them, for their
    sources' notices: cargo-about's list leaves them out."""
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--frozen"],
        cwd=ROOT, check=True, capture_output=True, text=True,
    ).stdout)
    return {
        f"{p['name']} {p['version']}": p
        for p in meta["packages"]
        if p["name"] in COMPILED_IN and p["source"]
    }


def main():
    data = json.load(open(sys.argv[1]))
    pkgs = {
        c["package"]["name"]: c["package"]
        for c in data["crates"]
        if c["package"]["source"]
    }
    # (Every version of each, for its sources' notices: 18-E5.)
    every = {
        f"{c['package']['name']} {c['package']['version']}": c["package"]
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

    # What is written for each crate, to tell which copyright lines of its
    # sources it already holds.
    texts = {}
    for g in groups.values():
        for c in g["crates"]:
            texts[c.rsplit(" ", 1)[0]] = texts.get(c.rsplit(" ", 1)[0], "") + "\n" + g["text"]
    for name, files in EXTRA_FILES.items():
        src = Path(pkgs[name]["manifest_path"]).parent
        texts[name] = texts.get(name, "") + "\n" + "\n".join((src / f).read_text() for f in files)
    for f, crates in SUPPLEMENTS.items():
        for n in crates:
            texts[n] = texts.get(n, "") + "\n" + (HERE / "supplements" / f).read_text()
    found, blocks = source_notices(every | compiled_in(), texts)
    if "--found" in sys.argv:
        for name, lines in found.items():
            for line in sorted(lines):
                print(f"{name}\t{line}")
        return
    listed = {}
    for entry in SOURCE_NOTICES.read_text().splitlines():
        if entry and not entry.startswith("#"):
            name, line = entry.split("\t", 1)
            listed.setdefault(name, set()).add(line)
    errors = []
    for name in sorted(found.keys() | listed.keys()):
        new = set(found.get(name, {})) - listed.get(name, set())
        gone = listed.get(name, set()) - set(found.get(name, {}))
        errors += [f"{name}: {line!r} (in {found[name][line]}) isn't in source-notices.txt" for line in sorted(new)]
        errors += [f"{name}: {line!r} is in source-notices.txt and no longer found" for line in sorted(gone)]
    used = used_protocols(pkgs, ROOT)
    expected = {c: set(xs) for c, xs in PROTOCOLS.items()}
    if used != expected:
        errors.append(f"the Wayland protocols used aren't PROTOCOLS: {sorted((c, sorted(x)) for c, x in used.items())}")
    if errors:
        sys.exit("render.py: " + "\n  ".join(errors))
    for key, held in sorted(blocks.items()):
        body = "\n\n".join(f"{rel}:\n\n{block}" for block, rel in sorted(held.items(), key=lambda b: (b[1], b[0])))
        out.append(section(
            f"{key}: the notices in its sources that the texts above leave out, whole",
            body,
        ))
    for crate, xmls in sorted(used.items()):
        pkg = pkgs[crate]
        src = Path(pkg["manifest_path"]).parent
        body = []
        for xml in sorted(xmls):
            block = copyright_block(src / xml)
            if block is None:
                sys.exit(f"render.py: {crate} {xml}: no <copyright>")
            body.append(f"{xml}:\n\n{block}")
        out.append(section(
            f"{crate} {pkg['version']}: the copyright notices of the protocols DGMNB is built with",
            "\n\n".join(body),
        ))
    written = "\n".join(out)
    unread = unread_notices(data, written)
    if unread:
        sys.exit(
            "render.py: not reproduced (read each, then add it to EXTRA_FILES or NOT_NOTICES):\n  "
            + "\n  ".join(unread)
        )
    sys.stdout.write(written)


main()
