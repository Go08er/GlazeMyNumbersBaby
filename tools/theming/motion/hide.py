#!/usr/bin/env python3
"""Hides what is on a compositor's screen, until it is stopped (SIGTERM).

    hide.py cover        an opaque layer over everything, which takes no focus
    hide.py window WxH   an opaque window, which the compositor may give the
                         focus; `window full` asks for the whole screen
    hide.py lock         the session locked (ext-session-lock), with no
                         surface of its own; unlocked again as it is stopped
    hide.py asleep       every display off (KWin's dpms); on again as it is
                         stopped

It prints "ready" once it has hidden what it hides. motion.py runs it on the
private compositors it starts; `lock` and `asleep` are not for a desktop in
use. Plain Wayland wire protocol over the socket, standard library only, as
realinput/vptr.py.
"""

import os
import signal
import socket
import struct
import sys
import threading
import time

DISPLAY, REGISTRY = 1, 2


def string(s):
    b = s.encode() + b"\0"
    return struct.pack("<I", len(b)) + b + b"\0" * (-len(b) % 4)


def uints(*n):
    return struct.pack(f"<{len(n)}I", *n)


class Wayland:
    def __init__(self):
        name = os.environ["WAYLAND_DISPLAY"]
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], name))
        self.buf = b""
        self.last = REGISTRY
        self.globals = []
        # What to do with an object's event: (object, opcode) -> f(body).
        self.on = {(REGISTRY, 0): self.a_global, (DISPLAY, 0): self.error}
        self.send(DISPLAY, 1, uints(REGISTRY))
        self.roundtrip()

    def a_global(self, body):
        name, n = struct.unpack_from("<II", body)
        interface = body[8 : 8 + n - 1].decode()
        (version,) = struct.unpack_from("<I", body, 8 + n + (-n % 4))
        self.globals.append((interface, name, version))

    def error(self, body):
        obj, code, n = struct.unpack_from("<III", body)
        text = body[12 : 12 + n - 1].decode(errors="replace")
        sys.exit(f"hide.py: the compositor says of object {obj}: {text} ({code})")

    def new(self):
        self.last += 1
        return self.last

    def send(self, obj, op, payload=b"", fd=None):
        data = struct.pack("<II", obj, ((8 + len(payload)) << 16) | op) + payload
        if fd is None:
            self.sock.sendall(data)
        else:
            socket.send_fds(self.sock, [data], [fd])

    def bind_all(self, interface, version):
        """Every global of `interface` (each output is one), bound."""
        found = []
        for name, number, offered in self.globals:
            if name == interface:
                new = self.new()
                version = min(version, offered)
                self.send(REGISTRY, 0, uints(number) + string(name) + uints(version, new))
                found.append(new)
        if not found:
            sys.exit(f"hide.py: the compositor has no {interface}")
        return found

    def bind(self, interface, version=1):
        return self.bind_all(interface, version)[0]

    def events(self):
        """Waits for something to be said, and answers it."""
        got = self.sock.recv(65536)
        if not got:
            sys.exit("hide.py: the compositor has gone")
        self.buf += got
        while len(self.buf) >= 8:
            obj, word = struct.unpack_from("<II", self.buf)
            size, op = word >> 16, word & 0xFFFF
            if len(self.buf) < size:
                return
            body, self.buf = self.buf[8:size], self.buf[size:]
            if (obj, op) in self.on:
                self.on[obj, op](body)

    def until(self, said):
        while not said:
            self.events()

    def roundtrip(self):
        done = []
        callback = self.new()
        self.on[callback, 0] = done.append
        self.send(DISPLAY, 0, uints(callback))
        self.until(done)


class Surface:
    """A surface of one opaque colour, filled when it is told its size."""

    def __init__(self, way):
        self.way = way
        self.compositor = way.bind("wl_compositor", 4)
        self.shm = way.bind("wl_shm")
        self.id = way.new()
        way.send(self.compositor, 0, uints(self.id))
        self.shown = []

    def commit(self):
        self.way.send(self.id, 6)

    def fill(self, width, height):
        way, size = self.way, width * height * 4
        fd = os.memfd_create("hide")
        os.write(fd, b"\x30\x30\x30\xff" * (width * height))
        pool, buffer, region = way.new(), way.new(), way.new()
        way.send(self.shm, 0, uints(pool, size), fd)
        os.close(fd)
        # XRGB: there is no alpha to see through; and the region says so too.
        way.send(pool, 0, uints(buffer, 0, width, height, width * 4, 1))
        way.send(self.compositor, 1, uints(region))
        way.send(region, 1, uints(0, 0, width, height))
        way.send(self.id, 4, uints(region))
        way.send(self.id, 1, uints(buffer, 0, 0))
        way.send(self.id, 9, uints(0, 0, width, height))
        self.commit()
        self.shown.append(True)


def cover(way):
    surface = Surface(way)
    shell = way.bind("zwlr_layer_shell_v1")
    layer = way.new()
    # The overlay layer (3), anchored to all four sides (15), over the
    # panels' room too (-1). No keyboard, which is how it starts.
    way.send(shell, 0, uints(layer, surface.id, 0, 3) + string("hide"))
    way.send(layer, 1, uints(15))
    way.send(layer, 2, struct.pack("<i", -1))

    def configure(body):
        serial, width, height = struct.unpack("<III", body)
        way.send(layer, 6, uints(serial))
        surface.fill(width, height)

    way.on[layer, 0] = configure
    surface.commit()
    way.until(surface.shown)


def window(way, size):
    surface = Surface(way)
    base = way.bind("xdg_wm_base")
    way.on[base, 0] = lambda serial: way.send(base, 3, serial)
    shell, top = way.new(), way.new()
    way.send(base, 2, uints(shell, surface.id))
    way.send(shell, 1, uints(top))
    way.send(top, 2, string("hide"))
    way.send(top, 3, string("hide"))
    want = [640, 480]
    if size == "full":
        way.send(top, 11, uints(0))
    else:
        want = [int(n) for n in size.split("x")]

    def told(body):
        width, height = struct.unpack_from("<ii", body)
        if width > 0 and height > 0:
            want[:] = width, height

    def configure(serial):
        way.send(shell, 4, serial)
        surface.fill(*want)

    way.on[top, 0] = told
    way.on[shell, 0] = configure
    surface.commit()
    way.until(surface.shown)


def lock(way):
    manager = way.bind("ext_session_lock_manager_v1")
    held, locked = way.new(), []
    way.on[held, 0] = lambda _: locked.append(True)
    way.on[held, 1] = lambda _: sys.exit("hide.py: the compositor refused the lock")
    way.send(manager, 1, uints(held))
    way.until(locked)
    return lambda: way.send(held, 2)


def asleep(way):
    manager = way.bind("org_kde_kwin_dpms_manager")
    displays = []
    for output in way.bind_all("wl_output", 1):
        displays.append(way.new())
        way.send(manager, 0, uints(displays[-1], output))

    def power(mode):
        for display in displays:
            way.send(display, 0, uints(mode))

    power(3)
    return lambda: power(0)


def main():
    what = sys.argv[1:]
    signal.pthread_sigmask(signal.SIG_BLOCK, [signal.SIGTERM])
    way = Wayland()
    if what == ["cover"]:
        undo = cover(way)
    elif what[:1] == ["window"] and len(what) == 2:
        undo = window(way, what[1])
    elif what == ["lock"]:
        undo = lock(way)
    elif what == ["asleep"]:
        undo = asleep(way)
    else:
        sys.exit(__doc__)
    way.roundtrip()
    print("ready", flush=True)

    def answer():
        while True:
            way.events()

    # The compositor answered (its pings, a new size) until it is stopped.
    threading.Thread(target=answer, daemon=True).start()
    signal.sigwait([signal.SIGTERM])
    if undo:
        undo()
        # Time for the compositor to do it before this client is gone.
        time.sleep(0.3)


main()
