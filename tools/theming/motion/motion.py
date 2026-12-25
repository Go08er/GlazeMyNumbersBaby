#!/usr/bin/env python3
"""Does a theme's motion stop while nobody sees GMNB, and only then?

    motion.py sway|weston|kwin|mutter [--kinds K,…] [--cases C,…]
    motion.py here [--kinds K] [--why]

The first runs GMNB with a theme that counts its hook's calls (theme/), or
with a built-in theme (its id as the kind: GMNB counts its frames), on a
private headless compositor, hides it in each way that compositor can, and
prints the calls and the processor time seen, hidden and seen again. The
second runs it on the desktop it is started from and prints a line a second,
for a person to lock the screen, close the lid and so on. README.md beside
the folder ("Does motion stop?") says what each case and column is.
"""

import argparse
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
APP_ID = "io.github.Go08er.GlazeMyNumbersBaby"
KINDS = ["frame", "drift", "same"]
THEMES = ["aurora", "dapple", "glaze", "sprinkles", "swirls"]
# The longest `dt` a frame is told, in milliseconds (sched.rs's MAX_DT).
MAX_DT = 250
# Longer than the 45 s after which every theme stopped until 0.5.
ALONE = 50.0


class App:
    """GMNB with the counting theme, and the calls it has printed."""

    def __init__(self, args, kind, home, env=()):
        clean = {k: v for k, v in os.environ.items() if not k.startswith("GMNB_")}
        if args.where == "here":
            # A GMNB already running there would be asked to open a window
            # and this one would end: it gets no bus to ask on.
            clean["DBUS_SESSION_BUS_ADDRESS"] = "unix:path=/nonexistent"
        for name in ["config", "data", "cache", "state"]:
            (home / name).mkdir(parents=True, exist_ok=True)
            clean[f"XDG_{name.upper()}_HOME"] = str(home / name)
        clean.update(
            GDK_BACKEND="wayland",
            GSK_RENDERER=args.renderer,
            GTK_A11Y="none",
            GSETTINGS_BACKEND="memory",
            GMNB_ACCENT="none",
            GMNB_SOUND="null",
            GMNB_SIZE="600x500",
        )
        if kind in THEMES:
            # GMNB says every 350 ms how many frames each layer has drawn.
            clean["GMNB_THEME_DIR"] = str(REPO / "apps/gmnb/themes" / kind)
            clean["GMNB_STEPS"] = "wait:100;stats;" * 6000
        else:
            clean["GMNB_THEME_DIR"] = str(HERE / "theme")
            clean["GMNB_THEME_OPTIONS"] = f"kind={kind}"
        clean.update(env)
        self.calls = []  # (when it was read, its dt in ms; None: not told)
        self.drawn = 0
        self.said = []
        self.on_line = None
        self.child = subprocess.Popen(
            [args.bin], env=clean, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True
        )
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.child.stderr:
            if call := re.search(r": motion dt=(\d+)$", line.rstrip()):
                self.calls.append((time.monotonic(), int(call[1])))
            elif told := re.search(r"\bframes: \[([\d, ]+)\]", line):
                drawn = sum(int(n) for n in told[1].split(","))
                self.calls += [(time.monotonic(), None)] * (drawn - self.drawn)
                self.drawn = drawn
            elif self.on_line:
                self.on_line(line.rstrip())
            else:
                self.said.append(line)

    def between(self, start, end):
        return [dt for at, dt in self.calls.copy() if start <= at < end]

    def cpu(self):
        """Seconds of processor time it has used."""
        stat = Path(f"/proc/{self.child.pid}/stat").read_text()
        fields = stat.rpartition(")")[2].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")

    def measure(self, seconds):
        """Its calls in the next `seconds`, and the % of one core it used."""
        start, used = time.monotonic(), self.cpu()
        time.sleep(seconds)
        end = time.monotonic()
        return len(self.between(start, end)), 100 * (self.cpu() - used) / (end - start)

    def moving(self):
        """Waits for it to be drawn a few times."""
        until = time.monotonic() + 30
        while len(self.calls) < 3:
            if self.child.poll() is not None or time.monotonic() > until:
                fail("GMNB didn't draw the theme:\n" + "".join(self.said))
            time.sleep(0.1)
        time.sleep(2)


def fail(why):
    sys.exit(f"motion.py: {why}")


def stop(child):
    child.terminate()
    try:
        child.wait(3)
    except subprocess.TimeoutExpired:
        child.kill()
        child.wait()


def wait_for(what, found):
    until = time.monotonic() + 15
    while not (got := found()):
        if time.monotonic() > until:
            fail(f"no {what}")
        time.sleep(0.1)
    return got


def hidden_by(*what):
    """A case that hide.py makes: started, and stopped again."""

    def hide(_):
        child = subprocess.Popen(
            [sys.executable, "-I", str(HERE / "hide.py"), *what], stdout=subprocess.PIPE, text=True
        )
        if child.stdout.readline().strip() != "ready":
            child.kill()
            fail(f"hide.py {' '.join(what)} failed")
        return lambda: stop(child)

    return hide


def frozen(app):
    """The process stopped and let go on: the gap a sleep leaves, but on a
    clock that went on."""
    app.child.send_signal(signal.SIGSTOP)
    return lambda: app.child.send_signal(signal.SIGCONT)


class Compositor:
    # How long the layers get to stop, in seconds.
    grace = 1.5
    env = {}
    needs = []

    def __init__(self, home):
        self.home = home
        self.children = []

    def spawn(self, *command, env=()):
        log = open(self.home / f"{command[0]}.log", "w")
        child = subprocess.Popen(
            command, env={**os.environ, **self.env, **dict(env)}, stdout=log, stderr=log
        )
        self.children.append(child)

    def start(self):
        self.spawn(*self.command())
        run = Path(os.environ["XDG_RUNTIME_DIR"])
        socket = wait_for(
            "socket of the compositor's (its log is in --keep's folder)",
            lambda: next((s for s in run.glob("wayland-*") if s.is_socket()), None),
        )
        os.environ["WAYLAND_DISPLAY"] = socket.name

    def stop(self):
        for child in reversed(self.children):
            stop(child)

    def goes_on(self, case, kind, renderer):
        """Whether motion is known to go on there: README.md says why."""
        return False


class Sway(Compositor):
    needs = ["sway", "swaymsg", "wtype"]
    env = {"WLR_BACKENDS": "headless", "WLR_LIBINPUT_NO_DEVICES": "1", "WLR_RENDERER": "pixman"}

    def command(self):
        config = self.home / "sway.conf"
        # No X: its sockets would be in /tmp/.X11-unix, beside the desktop's own.
        config.write_text(
            "xwayland disable\n"
            "output HEADLESS-1 resolution 1000x800\n"
            "default_border none\n"
            "focus_follows_mouse no\n"
            'for_window [app_id=".*"] floating enable, move position 0 0\n'
            'for_window [app_id="hide"] move position 700 600\n'
        )
        return "sway", "--unsupported-gpu", "-c", str(config)

    def start(self):
        super().start()
        run = Path(os.environ["XDG_RUNTIME_DIR"])
        ipc = wait_for("sway IPC", lambda: next(run.glob("sway-ipc.*.sock"), None))
        os.environ["SWAYSOCK"] = str(ipc)
        # A headless seat has no keyboard, and then no window is in use: this
        # holds a virtual one open and types nothing.
        self.spawn("wtype", "-s", "3600000")
        time.sleep(0.5)

    @staticmethod
    def msg(*words):
        subprocess.run(["swaymsg", "-q", "--", *words], check=True)

    def by(self, hide, show):
        def go(_):
            self.msg(hide)
            return lambda: self.msg(show)

        return go

    def cases(self):
        window = f'[app_id="{APP_ID}"]'
        return {
            "inactive": hidden_by("window", "200x150"),
            "behind": hidden_by("window", "full"),
            "covered": hidden_by("cover"),
            "workspace": self.by("workspace 2", "workspace 1"),
            "minimised": self.by(f"{window} move scratchpad", f"{window} scratchpad show"),
            "locked": hidden_by("lock"),
            "asleep": self.by("output HEADLESS-1 power off", "output HEADLESS-1 power on"),
            "frozen": frozen,
        }

    def goes_on(self, case, kind, renderer):
        # (Not `inactive`: there it must go on, and nothing excuses a stop.)
        return kind == "same" and renderer != "cairo" and case not in ("inactive", "frozen")


class Weston(Compositor):
    needs = ["weston"]

    def command(self):
        return (
            "weston",
            "--no-config",
            "--backend=headless",
            "--renderer=pixman",
            "--socket=wayland-motion",
            "--idle-time=0",
            "--width=1000",
            "--height=800",
        )

    def cases(self):
        return {"behind": hidden_by("window", "full"), "frozen": frozen}

    def goes_on(self, case, kind, renderer):
        return kind == "same" and renderer != "cairo" and case == "behind"


class Mutter(Compositor):
    needs = ["mutter"]
    # It says that a window is suspended 3 s after it is hidden.
    grace = 4.0

    def command(self):
        return (
            "mutter",
            "--headless",
            "--wayland",
            "--no-x11",
            "--virtual-monitor=1000x800",
            "--wayland-display=wayland-motion",
        )

    def cases(self):
        return {"behind": hidden_by("window", "full"), "frozen": frozen}


class KWin(Compositor):
    needs = ["kwin_wayland", "dbus-send"]
    env = {"KWIN_WAYLAND_NO_PERMISSION_CHECKS": "1"}
    scripts = 0

    def command(self):
        return (
            "kwin_wayland",
            "--virtual",
            "--width=1000",
            "--height=800",
            "--socket=wayland-motion",
            "--no-lockscreen",
            "--no-global-shortcuts",
        )

    def script(self, code):
        """Runs `code` as a KWin script, over the private bus."""
        self.scripts += 1
        name = f"motion{self.scripts}"
        file = self.home / f"{name}.js"
        file.write_text(
            "const named = (id) => workspace.windowList().find("
            "(w) => w.desktopFileName == id || w.resourceClass == id);\n" + code
        )
        send = ["dbus-send", "--print-reply=literal", "--dest=org.kde.KWin"]
        load = [*send, "/Scripting", "org.kde.kwin.Scripting.loadScript"]
        load += [f"string:{file}", f"string:{name}"]
        said = subprocess.run(load, check=True, capture_output=True, text=True).stdout
        number = said.split()[-1]
        subprocess.run(
            [*send, f"/Scripting/Script{number}", "org.kde.kwin.Script.run"],
            check=True,
            capture_output=True,
        )
        time.sleep(0.5)

    def by(self, hide, show):
        def go(_):
            self.script(hide)
            return lambda: self.script(show)

        return go

    def window(self, size):
        """hide.py's window, made the one in use whatever KWin makes of a
        window that asks for the focus by itself."""

        def go(app):
            undo = hidden_by("window", size)(app)
            self.script('workspace.activeWindow = named("hide");')
            return undo

        return go

    def cases(self):
        gmnb = f'named("{APP_ID}")'
        return {
            "inactive": self.window("200x150"),
            "behind": self.window("full"),
            "covered": hidden_by("cover"),
            "workspace": self.by(
                "if (workspace.desktops.length < 2) workspace.createDesktop(1, 'two');\n"
                "workspace.currentDesktop = workspace.desktops[1];",
                "workspace.currentDesktop = workspace.desktops[0];\n"
                f"workspace.activeWindow = {gmnb};",
            ),
            "minimised": self.by(
                f"{gmnb}.minimized = true;",
                f"{gmnb}.minimized = false; workspace.activeWindow = {gmnb};",
            ),
            "asleep": hidden_by("asleep"),
            "frozen": frozen,
        }

    def goes_on(self, case, kind, renderer):
        return case in ("covered", "behind")


COMPOSITORS = {"sway": Sway, "weston": Weston, "mutter": Mutter, "kwin": KWin}


def cases_of(args, compositor):
    cases = {"alone": None, **compositor.cases()}
    for case in args.cases or []:
        if case not in cases:
            fail(f"no case {case} on {args.where}; it has {', '.join(cases)}")
    return {case: hide for case, hide in cases.items() if case in (args.cases or cases)}


def heading(args):
    print(f"{args.where}, GSK_RENDERER={args.renderer}")
    print(f"{'':20}   {'seen':^14}   {'hidden':^22}   {'seen again':^14}")
    print(
        f"{'kind':9} {'case':10}   {'calls/s':>7} {'cpu %':>6}"
        f"   {'at first':>8} {'calls':>6} {'cpu %':>6}   {'dt ms':>6} {'calls/s':>7}",
        flush=True,
    )


def run(args, home):
    """The cases, on the private compositor: whether each did as it should."""
    compositor = COMPOSITORS[args.where](home)
    cases = cases_of(args, compositor)
    good = True
    try:
        compositor.start()
        for kind in args.kinds:
            app = App(args, kind, home / kind)
            try:
                app.moving()
                for case, hide in cases.items():
                    known = compositor.goes_on(case, kind, args.renderer)
                    good &= one(app, args, kind, case, hide, known, compositor.grace)
            finally:
                # (Let go on first, if a case stopped it.)
                app.child.send_signal(signal.SIGCONT)
                stop(app.child)
    finally:
        compositor.stop()
    return good


def one(app, args, kind, case, hide, known, grace):
    """One case of one kind of motion: a line, and whether it is as it
    should be."""
    seconds = args.seconds
    calls, cpu = app.measure(seconds)
    seen = f"{kind:9} {case:10}   {calls / seconds:7.1f} {cpu:6.1f}"
    if hide is None:
        # Nothing touched for longer than it took to stop until 0.5.
        time.sleep(ALONE)
        calls, cpu = app.measure(seconds)
        print(f"{seen}   after {ALONE:.0f} s alone: {calls / seconds:.1f} calls/s, {cpu:.1f} %", end="")
        good = calls > 0
        print(f"   {'goes on' if good else 'STOPPED'}", flush=True)
        return good
    hidden_at = time.monotonic()
    show = hide(app)
    try:
        time.sleep(grace)
        first = len(app.between(hidden_at, time.monotonic()))
        calls, cpu = app.measure(seconds)
    finally:
        shown_at = time.monotonic()
        show()
    time.sleep(2)
    after = app.between(shown_at, time.monotonic())
    dt = after[0] if after else None
    still = calls == 0
    back = len(after) > 1 and (dt is None or dt <= MAX_DT)
    if case == "inactive":
        # Seen all the while, only not in use: it must not stop.
        verdict = "STOPPED" if still else "goes on"
        still = not still
    else:
        verdict = "stops" if still else "GOES ON, as known" if known else "GOES ON"
    if not back:
        verdict += ", AND DOESN'T COME BACK" if len(after) < 2 else ", AND COMES BACK WITH A JUMP"
    print(
        f"{seen}   {first:8} {calls:6} {cpu:6.1f}   {'-' if dt is None else dt:>6}"
        f" {len(after) / 2:7.1f}   {verdict}",
        flush=True,
    )
    return (still or known) and back


def here(args, home):
    """On the desktop it is started from: a line a second, until GMNB is
    closed or Ctrl+C."""
    env = {}
    if args.why:
        env["GDK_DEBUG"] = "events"
    app = App(args, args.kinds[0], home, env)
    states = [None]

    def configured(line):
        # GDK's own word on each state the desktop gives the window.
        if told := re.search(r"configure, surface \S+ \S+,(.*)$", line):
            if told[1] != states[0]:
                states[0] = told[1]
                at, says = time.strftime("%H:%M:%S"), told[1] or " nothing"
                print(f"{at}  the desktop says:{says}", flush=True)

    # (Set even without --why: what GMNB says isn't kept for hours.)
    app.on_line = configured
    print("time      calls  cpu %  dt of the first, ms")
    try:
        while app.child.poll() is None:
            start, used = time.monotonic(), app.cpu()
            time.sleep(1)
            end = time.monotonic()
            calls = app.between(start, end)
            app.calls = [call for call in app.calls if call[0] >= end]
            cpu = 100 * (app.cpu() - used) / (end - start)
            first = calls[0] if calls else "-"
            print(f"{time.strftime('%H:%M:%S')}  {len(calls):5} {cpu:6.1f}  {first}", flush=True)
    except (KeyboardInterrupt, FileNotFoundError, ProcessLookupError):
        pass
    finally:
        stop(app.child)
    return True


def arguments():
    parser = argparse.ArgumentParser(description=__doc__.partition("\n")[0])
    parser.add_argument("where", choices=[*COMPOSITORS, "here"])
    parser.add_argument("--bin", default=str(REPO / "target/release/gmnb"), help="the gmnb to run")
    names = lambda text: text.split(",")  # noqa: E731
    parser.add_argument("--kinds", type=names, default=None, help=f"of {', '.join(KINDS + THEMES)}")
    parser.add_argument("--cases", type=names, default=None, help="only these cases")
    parser.add_argument("--seconds", type=float, default=3.0, help="how long each count is")
    parser.add_argument("--renderer", default="cairo", help="GSK_RENDERER (cairo)")
    parser.add_argument("--why", action="store_true", help="here: what the desktop says of the window")
    parser.add_argument(
        "--jobs",
        type=int,
        default=len(os.sched_getaffinity(0)),
        help="how many private sessions at once (1: the steadiest cpu %%)",
    )
    parser.add_argument("--keep", help="keep the profiles and logs in this new folder")
    args = parser.parse_args()
    args.kinds = args.kinds or (KINDS if args.where != "here" else KINDS[:1])
    if unknown := set(args.kinds) - set(KINDS + THEMES):
        fail(f"no kind {', '.join(sorted(unknown))}")
    if not os.access(args.bin, os.X_OK):
        fail(f"no {args.bin}: build GMNB, or name one with --bin")
    return args


def private(args):
    """Each kind of motion in a private session of its own, and the long wait
    of `alone` in another, side by side: whether all did as they should."""
    needs = ["dbus-run-session", "unshare", *COMPOSITORS[args.where].needs]
    if missing := [need for need in needs if not shutil.which(need)]:
        fail(f"{args.where} needs {', '.join(missing)} on PATH (README.md says how)")
    if args.keep:
        Path(args.keep).mkdir(parents=True)
    cases = list(cases_of(args, COMPOSITORS[args.where](None)))
    split = [[c for c in cases if c == "alone"], [c for c in cases if c != "alone"]]
    parts = [(kind, some) for some in split if some for kind in args.kinds]
    heading(args)
    good = True
    with ThreadPoolExecutor(max(args.jobs, 1)) as pool:
        going = [pool.submit(session, args, *part) for part in parts]
        try:
            for done in as_completed(going):
                code, said = done.result()
                print(said, end="", flush=True)
                good &= code == 0
        except BaseException:
            # Stopped (Ctrl+C, SIGTERM): the sessions end before this does.
            STOPPED.set()
            pool.shutdown(cancel_futures=True)
            raise
    return 0 if good else 1


# Set when the sessions are to end early.
STOPPED = threading.Event()


def session(args, kind, cases):
    """Starts this script again on a D-Bus and in a runtime folder of its
    own, with no network and nothing of the desktop's it was started from:
    its exit status and what it printed."""
    # (Short: a socket's path has room for 107 bytes.)
    with tempfile.TemporaryDirectory(prefix="motion.") as made:
        home = Path(made)
        if args.keep:
            home = Path(args.keep).resolve() / f"{kind}-{cases[0]}"
            home.mkdir()
        runtime = Path(made) / "run"
        runtime.mkdir(mode=0o700)
        kept = ("PATH", "HOME", "USER", "LANG", "TMPDIR", "XDG_DATA_DIRS", "LD_LIBRARY_PATH")
        # (Where Mesa is, for a compositor that needs it to draw in software.)
        kept += ("__EGL_VENDOR_LIBRARY_FILENAMES", "LIBGL_DRIVERS_PATH", "LIBGL_ALWAYS_SOFTWARE")
        env = {k: v for k, v in os.environ.items() if k in kept}
        env.update(XDG_RUNTIME_DIR=str(runtime), MOTION_HOME=str(home))
        for name in ["config", "data", "cache", "state"]:
            (home / "session" / name).mkdir(parents=True)
            env[f"XDG_{name.upper()}_HOME"] = str(home / "session" / name)
        ids = [f"--map-user={os.getuid()}", f"--map-group={os.getgid()}"]
        bus = f"--config-file={HERE.parent / 'privbus.conf'}"
        command = ["unshare", "--user", "--net", *ids, "dbus-run-session", bus, "--"]
        command += [sys.executable, "-I", str(HERE / "motion.py"), *sys.argv[1:]]
        command += ["--kinds", kind, "--cases", ",".join(cases)]
        # A process group of its own: a Ctrl+C reaches only the first script,
        # which then asks all of them to end and waits for the last.
        said = home / "said.txt"
        with open(said, "w") as out:
            inner = subprocess.Popen(
                command, env=env, stdout=out, stderr=out, start_new_session=True
            )
        try:
            while inner.poll() is None and not STOPPED.wait(0.2):
                pass
        finally:
            end_group(inner)
        return inner.returncode, said.read_text()


def end_group(leader):
    """Ends what is left of the group `leader` started, waiting for it."""
    for ask, patience in [(signal.SIGTERM, 15), (signal.SIGKILL, 5)]:
        until = time.monotonic() + patience
        while time.monotonic() < until:
            leader.poll()
            try:
                os.killpg(leader.pid, ask if ask else 0)
            except ProcessLookupError:
                return
            ask = 0
            time.sleep(0.1)


def main():
    args = arguments()
    if args.where == "here":
        with tempfile.TemporaryDirectory(prefix="motion.") as home:
            here(args, Path(home))
        return 0
    if home := os.environ.get("MOTION_HOME"):
        return 0 if run(args, Path(home)) else 1
    return private(args)


if __name__ == "__main__":
    # A stop from outside unwinds as Ctrl+C does: whatever was started ends.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))
    sys.exit(main())
