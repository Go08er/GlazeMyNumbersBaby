#!/usr/bin/env python3
"""recursion.py: no function written here calls itself (docs/directions.md).

    nix develop -c python3 -I tools/recursion/recursion.py [--show]

Finds every function of this repository that calls itself, directly or through
others, and every type that contains itself (its Clone, PartialEq, Debug and
drop call themselves), and compares them with known.txt beside this file.
Fails when one isn't in there, and when one in there is gone: the list only
gets shorter. --show prints all that was found, with the lines.

Rust, in every workspace of the repository: from the compiler's own output, so
what the compiler and macros write is seen too. In a build without
optimising, a call is a call instruction. A function whose address is only
taken (a closure, a trait object) may be called later: a cycle that needs such
a step is one that MAY call itself, for a person to look at.
Python, Luau and shell scripts: by the names in their source.

It can't see a function that is reached through a value from elsewhere, a
generic one that nothing here uses, the themes' modules with their optional
features, and nothing of C or C++. In a script, what no name shows (a lambda
that calls itself) isn't seen, and a method that calls another object's of the
same name is taken for one that calls itself.

Each run first finds what is planted in planted/: the functions and types there
whose names begin with "bad", those with "bad_may" as ones that may, and none
whose names begin with "good".
"""
import ast
import glob
import json
import os
import re
import subprocess
import sys
from collections import defaultdict
from multiprocessing import Pool

HERE = os.path.dirname(os.path.realpath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
TARGET = f"{ROOT}/target/recursion"
PLANTED = "tools/recursion/planted/"


def cycles(edges):
    """The groups of a graph whose members all reach each other (Tarjan's
    algorithm, with a list for its stack)."""
    number, low, on, stack, found = {}, {}, set(), [], []
    for root in list(edges):
        if root in number:
            continue
        work = [(root, iter(edges[root]))]
        number[root] = low[root] = len(number)
        stack.append(root)
        on.add(root)
        while work:
            node, rest = work[-1]
            step = next(rest, None)
            if step is None:
                work.pop()
                if work:
                    low[work[-1][0]] = min(low[work[-1][0]], low[node])
                if low[node] == number[node]:
                    group = []
                    while not group or group[-1] != node:
                        group.append(stack.pop())
                        on.discard(group[-1])
                    if len(group) > 1 or node in edges.get(node, ()):
                        found.append(group)
            elif step not in number:
                number[step] = low[step] = len(number)
                stack.append(step)
                on.add(step)
                work.append((step, iter(edges.get(step, ()))))
            elif step in on:
                low[node] = min(low[node], number[step])
    return found


# ------------------------------------------------------------------- Rust

NAME = r'@("(?:[^"\\]|\\.)*"|[-\w.$]+)'
CALL = re.compile(r"\b(?:call|invoke) [^@]*" + NAME + r"\(")
ANY = re.compile(NAME)
DEBUG = re.compile(r"!dbg !(\d+)")
SUBPROGRAM = re.compile(r'^!(\d+) = distinct !DISubprogram\(name: "[^"]*".*?file: !(\d+), line: (\d+)')
FILE = re.compile(r'^!(\d+) = !DIFile\(filename: "([^"]*)", directory: "([^"]*)"')
TRAITS = r"(?:Clone|PartialEq|Eq|Debug|Hash|PartialOrd|Ord|Default)"


def cargo(folder, *args):
    # (The dependencies aren't optimised either: nothing here is run.)
    config = ('profile.dev.opt-level=0', 'profile.dev.package."*".opt-level=0', 'profile.dev.debug=false')
    return ["cargo", *args, "--locked", *(f"--config={c}" for c in config)]


def workspaces():
    """{folder: its packages}: every workspace, and every crate outside of one."""
    found, seen = {}, set()
    for manifest in files("*Cargo.toml"):
        if manifest not in seen:
            run = subprocess.run(["cargo", "metadata", "--no-deps", "--format-version=1", "--locked"],
                                 cwd=os.path.dirname(f"{ROOT}/{manifest}"), capture_output=True, text=True, check=True)
            its = json.loads(run.stdout)
            found[os.path.relpath(its["workspace_root"], ROOT)] = its["packages"]
            seen |= {os.path.relpath(p["manifest_path"], ROOT) for p in its["packages"]}
    return found


def build():
    """Compiles all of it, and returns the names of the crates and the IR's files."""
    crates, packed, runs = set(), set(), []
    env = os.environ | {"RUSTC_WORKSPACE_WRAPPER": f"{HERE}/ir.sh", "CARGO_INCREMENTAL": "0"}
    env.pop("CARGO_TARGET_DIR", None)
    for folder, packages in workspaces().items():
        crates |= {t["name"].replace("-", "_") for p in packages for t in p["targets"]}
        packed |= {p["name"] for p in packages}
        wasm = {t["name"] for p in packages for t in p["targets"] if "cdylib" in t["crate_types"]}
        options = {p["name"]: list(p["features"]) for p in packages}
        flags = [f"--features={p}/{f}" for p, fs in options.items() for f in fs if f != "default"]
        if wasm:
            simd = env | {"RUSTFLAGS": "-C target-feature=+simd128"}
            runs.append((folder, ["build", "--workspace", "--target=wasm32-unknown-unknown"], simd))
            if len(packages) > len(wasm):  # a library whose tests run here
                libraries = [f"--package={p['name']}" for p in packages if p["targets"][0]["name"] not in wasm]
                runs.append((folder, ["build", "--all-targets", *libraries], env))
        else:
            runs.append((folder, ["build", "--workspace", "--all-targets", *flags], env))
    # Ours are compiled anew, so that no file is from an earlier state.
    # (Cargo keeps its record of a crate under the package's name.)
    for old in glob.glob(f"{TARGET}/*/**/*.ll", recursive=True):
        os.remove(old)
    for i, (folder, args, its) in enumerate(runs):
        target = f"{TARGET}/{i}"
        for old in glob.glob(f"{target}/**/.fingerprint/*", recursive=True):
            if os.path.basename(old).rpartition("-")[0] in packed:
                for part in glob.glob(f"{old}/*"):
                    os.remove(part)
        print(f"compiling {folder} ({' '.join(args)})", file=sys.stderr)
        subprocess.run(cargo(folder, *args, f"--target-dir={target}", "--quiet"), cwd=f"{ROOT}/{folder}", env=its, check=True)
    ir = glob.glob(f"{TARGET}/*/**/*.ll", recursive=True)
    if unread := crates - {re.sub(r"(-[0-9a-f]{16})?\.ll$", "", os.path.basename(file)) for file in ir}:
        sys.exit(f"The compiler left nothing to read of {', '.join(sorted(unread))}: this check is broken.")
    return crates, ir


def read_file(path):
    """What each function of one file calls and holds, what its tables hold,
    and where each function is written."""
    calls, holds, tables, where = defaultdict(set), defaultdict(set), defaultdict(set), {}
    sources, programs, place, inside = {}, {}, {}, None
    # A private name (@alloc_…, @vtable.3, @anon…) is this file's own.
    own = lambda n: n if n.startswith("_R") else f"{path}:{n}"
    with open(path, encoding="utf-8", errors="replace") as text:
        for line in text:
            if inside is not None:
                if line.startswith("}"):
                    inside = None
                elif "@" in line:
                    called = {n.strip('"') for n in CALL.findall(line)}
                    for n in (n.strip('"') for n in ANY.findall(line)):
                        if not n.startswith("llvm."):
                            (calls if n in called else holds)[inside].add(own(n))
            elif line.startswith("define "):
                inside = own(ANY.search(line).group(1).strip('"'))
                calls[inside]
                if m := DEBUG.search(line):
                    place[inside] = m.group(1)
            elif line.startswith("@"):
                names = [own(n.strip('"')) for n in ANY.findall(line)]
                tables[names[0]].update(names[1:])
            elif m := SUBPROGRAM.match(line):
                programs[m.group(1)] = (m.group(2), int(m.group(3)))
            elif m := FILE.match(line):
                sources[m.group(1)] = os.path.join(m.group(3), m.group(2))
    for name, sub in place.items():
        if sub in programs and programs[sub][0] in sources:
            where[name] = (sources[programs[sub][0]], programs[sub][1])
    return dict(calls), dict(holds), dict(tables), where


def read_ir(paths):
    calls, holds, tables, where = defaultdict(set), defaultdict(set), defaultdict(set), {}
    with Pool() as pool:
        for c, h, t, w in pool.imap_unordered(read_file, sorted(paths, key=os.path.getsize, reverse=True), 1):
            if c and not w:
                sys.exit("A file of the compiler's doesn't say where its functions are written: this check is broken.")
            # (A table that one file fills is named, empty, in others.)
            for whole, part in ((calls, c), (holds, h), (tables, t)):
                for n, v in part.items():
                    whole[n] |= v
            where.update(w)
    # What a table holds is held by who names the table, tables in tables too.
    for name in list(holds):
        todo, seen = list(holds[name]), set()
        while todo:
            n = todo.pop()
            if n not in seen:
                seen.add(n)
                todo.extend(tables.get(n, ()))
        holds[name] = {n for n in seen if n in calls} - calls[name]
    return calls, holds, where


def without_types(name):
    """A name without what stands in `<…>` after a word (the types it is for)."""
    out, depth, i = [], 0, 0
    while i < len(name):
        after = "::" if name.startswith("::<", i) else ""
        if depth == 0 and (after or name[i] == "<" and i and re.match(r"\w", name[i - 1])):
            depth, i = 1, i + len(after) + 1
        elif depth:
            depth += {"<": 1, ">": 0 if name[i - 1] == "-" else -1}.get(name[i], 0)
            i += 1
        else:
            out.append(name[i])
            i += 1
    return "".join(out)


def rust(crates, paths):
    """[(kind, file, function, line, cycle)]; kind is `calls` or `may`, or
    `type` with a type's name for the function."""
    calls, holds, where = read_ir(paths)
    names = sorted(set(calls).union(*calls.values()))
    plain = subprocess.run(["c++filt"], input="\n".join(names), capture_output=True, text=True, check=True).stdout
    plain = {n: re.sub(r"\[[0-9a-f]+\]", "", p) for n, p in zip(names, plain.split("\n"))}
    # GTK's macro registers a type once, and only tells GTK its functions.
    for n in calls:
        if re.search(r"(?: as [\w:]*ObjectSubclassType>::type_|::register_type)(?:$|::\{)", plain[n]):
            calls[n], holds[n] = set(), set()
    ours_type = re.compile(rf"(?:{'|'.join(sorted(crates))})::[\w:]+$")
    sources, known = {}, {}

    def look(n):
        """(type of ours, file, function, line), some of them None."""
        text = plain.get(n, n) if n.startswith("_R") else n.rpartition(":")[2]
        if m := re.search(r"(?:drop_glue|drop_in_place)::<(.*)>$", text):
            its_type = without_types(m.group(1))
            return (its_type, None, None, None) if ours_type.match(its_type) else None
        at, line = where.get(n, ("", 0))
        file = at.removeprefix(ROOT + "/")
        if file == at or file.startswith("target/"):
            return None
        text = without_types(re.sub(r"(?:::\{(?:\{)?closure[^}]*\}(?:\})?)+", "", text))
        # A derived impl has its place at the derive, not at a `fn`.
        if m := re.match(rf"<([\w:]+) as [\w:]*{TRAITS}>::\w+$", text):
            if file not in sources:
                sources[file] = open(f"{ROOT}/{file}", encoding="utf-8").read().split("\n")
            if " fn " not in " " + sources[file][line - 1]:
                return (m.group(1), None, None, None)
        # Without the modules: the file says them. (A file two crates share
        # is under another module in each.)
        text = re.sub(r"\b(?:[a-z_0-9]+::)+(?=[A-Z])", "", text).replace("<", "").replace(">", "")
        modules = set(re.split(r"[/.]", file)) | crates
        parts = text.split("::")
        while len(parts) > 1 and parts[0] in modules:
            parts.pop(0)
        return (None, os.path.normpath(file), "::".join(parts), line)

    def ours(n):
        if n not in known:
            known[n] = look(n)
        return known[n]

    found, certain = {}, set()
    for kind, edges in (("calls", calls), ("may", {n: calls[n] | holds[n] for n in calls})):
        for group in cycles(edges):
            members = set(group)
            if kind == "may":
                # The functions that hold the next step or hand it to a
                # library, if nothing here is known to call itself already.
                members = {n for n in group if ours(n) and any(m in holds[n] or not ours(m) for m in edges[n] & members)}
            mine = {m for m in map(ours, members) if m} - (certain if kind == "may" else set())
            if kind == "calls":
                certain |= {m for m in map(ours, group) if m}
            cycle = sorted({m[2] for m in map(ours, group) if m and m[2]})
            for its_type, file, name, line in mine:
                key = ("type", "", its_type) if its_type else (kind, file, name)
                first, others = found.get(key, (line or 0, cycle))
                found[key] = (min(line or 0, first), sorted({*cycle, *others}))
    # (Two crates that share a file may have it under different modules: one
    # name for each function, the shortest.)
    out = {}
    for (kind, file, name), (line, cycle) in sorted(found.items(), key=lambda f: (len(f[0][2]), f[0])):
        if kind != "may" or ("calls", file, name) not in found:
            out.setdefault((kind, file, line, name.rpartition("::")[2]) if file else name, (kind, file, name, line, cycle))
    return list(out.values())


# ----------------------------------------------------------------- scripts


def python(path, text):
    """{function: (line, what it may call)}. `x()` is a function of the file or
    of the function it stands in, `self.x()` and `y.x()` a method, if y isn't a
    module."""
    defs, uses, classes, todo = {}, defaultdict(set), set(), [(ast.parse(text), "", "", frozenset())]
    modules = {a.asname or a.name for n in ast.walk(todo[0][0]) if isinstance(n, ast.Import) for a in n.names}
    while todo:
        node, scope, inside, local = todo.pop()
        for child in ast.iter_child_nodes(node):
            if isinstance(child, (ast.FunctionDef, ast.AsyncFunctionDef)):
                name = scope + child.name
                defs[name] = child.lineno
                here = {a.arg for a in ast.walk(child.args) if isinstance(a, ast.arg)}
                here |= {n.id for n in ast.walk(child) if isinstance(n, ast.Name) and isinstance(n.ctx, ast.Store)}
                todo.append((child, name + ".", name, frozenset(here)))
            elif isinstance(child, ast.ClassDef):
                classes.add(scope + child.name)
                todo.append((child, f"{scope}{child.name}.", inside, local))
            else:
                if isinstance(child, ast.Name) and child.id not in local:
                    uses[inside].add(child.id)
                elif isinstance(child, ast.Attribute) and ast.unparse(child.value) not in {"super()", *modules}:
                    uses[inside].add("." + child.attr)
                todo.append((child, scope, inside, local))
    called = {}
    for name in defs:
        outer, _, last = name.rpartition(".")
        called[name] = "." + last if outer in classes else last
    return {n: (line, {d for d in defs if called[d] in uses[n]}) for n, line in defs.items()}


LUAU = re.compile(r"--\[(=*)\[.*?\]\1\]|--[^\n]*|\[(=*)\[.*?\]\2\]|\"(?:\\.|[^\"\\])*\"|'(?:\\.|[^'\\])*'"
                  r"|`(?:\\.|[^`\\])*`|[A-Za-z_]\w*(?:[.:][A-Za-z_]\w*)*|\S|\n", re.S)
# An `if` after one of these is a value: it has no `end`, but always an `else`.
# (After `then` and `else` it is what the `if` they belong to is.)
VALUE = ("=", "(", ",", "return", "{", "+", "-", "*", "/", "%", "^", "#", ".", "[", "<", ">",
         "and", "or", "not", "if", "elseif", "while", "until", "in")


def luau(path, text):
    """{function: (line, what it may call)}. `x()` is a function, `y.x()` and
    `y:x()` one of a table. What a function without a name does, the one
    around it does."""
    words, line = [], 1
    for m in LUAU.finditer(text):
        w = m.group(0)
        if w.startswith("`"):  # what stands in {…} in such a string is code
            words += [(n.group(0), line) for part in re.findall(r"\{([^}]*)\}", w) for n in LUAU.finditer(f"({part})")]
        if w.startswith(("`", "[[", "[=", '"', "'")):
            words.append(('""', line))
        elif not w.startswith(("--", "\n")):
            words.append((w, line))
        line += w.count("\n")
    # `open_`: a function's name, "" for another block, "?" for such an `if`.
    defs, called, uses, open_, own, value = {}, {}, defaultdict(set), [], {}, False
    word = lambda i: words[i][0] if 0 <= i < len(words) else ""
    for i, (w, line) in enumerate(words):
        if w == "if":
            before = word(i - 1)
            is_value = open_[-1:] == ["?"] if before == "then" else value if before == "else" else before in VALUE
            open_.append("?" if is_value else "")
        elif w == "else":
            value = open_[-1:] == ["?"]
            if value:
                open_.pop()
        elif w == "function":
            name, field = word(i + 1), False
            if name == "(" and word(i - 1) == "=":
                # `local name: its type = function`, or `name = function`.
                at = i - 2
                while at >= 0 and words[at][1] == line and word(at) not in ("local", "="):
                    at -= 1
                name = word(at + 1) if word(at) == "local" else word(i - 2)
                field = word(at) != "local" and word(i - 3) in ("{", ",", ";")
            if re.match(r"[A-Za-z_]", name):
                defs[name] = line
                called[name] = "." + re.split("[.:]", name)[-1] if field or re.search("[.:]", name) else name
            else:
                name = f"(line {line})"
            open_.append(name)
            first = last = next((j for j in range(i, len(words)) if word(j) == "("), i)
            while word(last) not in (")", ""):
                last += 1
            own[name] = {word(j) for j in range(first, last) if word(j - 1) != ":"}
        elif w in ("do", "repeat"):
            open_.append("")
        elif w in ("end", "until"):
            if open_[-1:] in ([], ["?"]):
                sys.exit(f"{path}:{line}: this reader lost count of the blocks: one too few")
            open_.pop()
        elif word(i - 1) not in ("function", ":") and not (word(i + 1) == "=" and word(i - 1) in ("{", ",", ";")):
            # (Not the name a function is given, a type, or a table's field.)
            inside = [name for name in open_ if name not in ("", "?")]
            named = [name for name in inside if name in defs]
            if named and not any(w in own[name] for name in inside):
                # (Without a call, `self.x` is a field as a rule.)
                uses[named[-1]].add(re.sub(r"^.*(?=[.:])", "", w).replace(":", ".") if word(i + 1) in ("(", "{", '""') else w)
    if open_:
        sys.exit(f"{path}: this reader lost count of the blocks: {len(open_)} still open at the end")
    return {n: (line, {d for d in defs if called[d] in uses[n]}) for n, line in defs.items()}


# `name() {`, `name() (` and `function name {`, the bracket also on the next line.
SHELL = re.compile(r"(?m)^([ \t]*)(?:(?:function[ \t]+)?([A-Za-z_][\w-]*)[ \t]*\(\)\s*([{(])"
                   r"|function[ \t]+([A-Za-z_][\w-]*)\s*(\{))(.*)$")
# Where a command stands: there, after a word or a sign, and after `NAME=value`.
COMMAND = r'(?m)(?:^|[;&|(){!`]|\b(?:if|then|elif|else|while|until|do)\b)\s*(?:\w+=(?:"[^"]*"|[^\s"])*\s+)*%s(?=[\s;&|<>)`]|$)'


def shell(path, text):
    defs, uses = {}, {}
    for m in SHELL.finditer(text):
        indent, body = m.group(1), m.group(6)
        name, close = m.group(2) or m.group(4), "\\}" if "{" in m.group(3, 5) else "\\)"
        # (On its own line it ends with `; }`, not with the `}` of a `${…}`.)
        if not re.search((r"[\s;]" if close == "\\}" else "") + close + r"\s*(#.*)?$", body):
            end = re.compile(rf"(?m)^{indent}{close}(?!\w)").search(text, m.end())
            body = text[m.start(6):end.start() if end else len(text)]
        defs[name] = text.count("\n", 0, m.start()) + 1
        uses[name] = re.sub(r"(^|\s)#.*", "", body)
    return {n: (line, {d for d in defs if re.search(COMMAND % re.escape(d), uses[n])}) for n, line in defs.items()}


def scripts(paths):
    found = []
    for path in paths:
        read = {".py": python, ".luau": luau, ".sh": shell}[os.path.splitext(path)[1]]
        with open(f"{ROOT}/{path}", encoding="utf-8") as text:
            defs = read(path, text.read())
        for group in cycles({n: called for n, (_, called) in defs.items()}):
            found += [("calls", path, n, defs[n][0], sorted(group)) for n in group]
    return found


# --------------------------------------------------------------------------


def files(*patterns):
    run = subprocess.run(["git", "ls-files", "-co", "--exclude-standard", *patterns], cwd=ROOT, capture_output=True, text=True, check=True)
    return sorted({f for f in run.stdout.split("\n") if f and os.path.exists(f"{ROOT}/{f}")})


def planted():
    """Whether what is planted is found, and nothing else there."""
    os.makedirs(TARGET, exist_ok=True)
    ir = f"{TARGET}/planted.ll"
    subprocess.run([f"{HERE}/ir.sh", "rustc", "--edition=2024", "--crate-name=planted", "--crate-type=lib",
                    "--emit=llvm-ir", "-o", ir, f"{PLANTED}planted.rs"], cwd=ROOT, check=True)
    found = rust({"planted"}, [ir]) + scripts(files(f"{PLANTED}*.py", f"{PLANTED}*.luau", f"{PLANTED}*.sh"))
    # (A type is found without a file.)
    found = {(file or f"{PLANTED}planted.rs", re.split("[.:]+", name)[-1], kind == "may") for kind, file, name, _, _ in found}
    there = set()
    for path in files(f"{PLANTED}*"):
        with open(f"{ROOT}/{path}", encoding="utf-8") as text:
            there |= {(path, name, name.startswith("bad_may")) for name in re.findall(r"\b(?:bad_|Bad)\w+", text.read())}
    if found != there:
        print(f"planted: not found {sorted(there - found)}, and found {sorted(found - there)}")
    return found == there and bool(there)


def main():
    if set(sys.argv[1:]) - {"--show"}:
        sys.exit(__doc__)
    if not planted():
        sys.exit("The planted cases aren't told apart: this check is broken.")
    crates, ir = build()
    found = rust(crates, ir) + scripts([f for f in files("*.py", "*.luau", "*.sh") if not f.startswith(PLANTED)])
    say = lambda kind, file, name: f"{kind} {file + ' ' if file else ''}{name}"
    now = {say(*f[:3]): f for f in found}
    if "--show" in sys.argv:
        for line, (_, _, _, at, cycle) in sorted(now.items()):
            print(f"{line}:{at}" + (f"   with {', '.join(cycle)}" if len(cycle) > 1 else ""))
    with open(f"{HERE}/known.txt", encoding="utf-8") as text:
        known = {l for l in text.read().split("\n") if l and not l.startswith("#")}
    for line in sorted(set(now) - known):
        kind, file, name, at, cycle = now[line]
        what = {"calls": "calls itself", "may": "may call itself, through a closure or a trait object", "type": "contains itself"}[kind]
        print(f"NEW   {file}:{at} {name} {what}" + (f" (with {', '.join(cycle)})" if len(cycle) > 1 else ""))
    for line in sorted(known - set(now)):
        print(f"GONE  {line}: take it out of tools/recursion/known.txt")
    count = {k: sum(1 for f in found if f[0] == k) for k in ("calls", "type", "may")}
    print(f"{count['calls']} functions call themselves, {count['type']} types contain themselves, {count['may']} may; {len(known)} known")
    sys.exit(set(now) != known)


if __name__ == "__main__":
    main()
