"""Opt-in source build. Keep provider overrides in memory for this run only."""
import base64
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading

from .stt import make_backend, wav_bytes


def runtime_backend(cfg, env_key):
    binary = os.environ.get("GOLOS_HELIUM")
    if not binary:
        return make_backend(cfg, env_key)
    cfg.setdefault("learning", {}).update(reviewer_enabled=False, reviewer_send_audio=False)
    cfg.setdefault("formatting", {}).update(enabled=False, send_audio=False)
    cfg.setdefault("stt", {})["backend"] = "helium"
    return Helium(binary)


def reference(cfg, context, terms, corrections):
    """Only currently permitted fields, including on historical retries."""
    flags = cfg.get("context", {})
    allowed = {}
    if flags.get("enabled", True):
        for key, limit in (("app_name", 100), ("window_title", 256),
                           ("text_before_cursor", 500), ("focused_field_text", 2000),
                           ("visible_text", 4000)):
            flag = "app_info" if key in ("app_name", "window_title") else key
            value = context.get(key)
            if flags.get(flag, True) and isinstance(value, str) and value:
                allowed[key] = value[-limit:]
    return {"context": allowed,
            "terms": [t[:100] for t in terms[-300:]],
            "corrections": [[a[:100], b[:100]] for a, b in corrections[-200:]]}


def capture_window(cfg, target, context):
    """Optional AX fallback. Never capture a display or guess a window."""
    flags = cfg.get("context", {})
    if (os.environ.get("GOLOS_WINDOW") != "1" or not flags.get("enabled", True)
            or not flags.get("visible_text", True) or context.get("visible_text")
            or not target.get("pid") or not target.get("window_title")):
        return None
    try:
        import Quartz as q
        if not q.CGPreflightScreenCaptureAccess():
            return None
        windows = q.CGWindowListCopyWindowInfo(q.kCGWindowListOptionOnScreenOnly, 0)
        matches = [int(w[q.kCGWindowNumber]) for w in windows
                   if w.get(q.kCGWindowOwnerPID) == target["pid"]
                   and w.get(q.kCGWindowLayer) == 0
                   and w.get(q.kCGWindowName) == target["window_title"]]
        if len(matches) != 1 or matches[0] <= 0:
            return None
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "window.jpg"
            for command in (["/usr/sbin/screencapture", "-x", "-o", "-t", "jpg",
                             "-l", str(matches[0]), str(path)],
                            ["/usr/bin/sips", "-Z", "1280", str(path)]):
                subprocess.run(command, check=True, timeout=1.5,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if 0 < path.stat().st_size <= 500_000:
                return base64.b64encode(path.read_bytes()).decode("ascii")
    except Exception:
        # Permissions, inaccessible windows and capture failures are nonfatal.
        return None
    return None


class Helium:
    def __init__(self, binary):
        self.binary = binary
        self.pending = None

    def _spawn(self):
        return subprocess.Popen([self.binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE)

    def prepare(self):
        self.cancel()
        try:
            self.pending = self._spawn()
        except OSError:
            # Report launch failure through normal History recovery on release.
            pass

    def cancel(self):
        proc, self.pending = self.pending, None
        if proc is not None:
            threading.Thread(target=proc.communicate, daemon=True).start()

    def dictate(self, audio, cfg, context, terms, corrections, image=None):
        hints = reference(cfg, context, terms, corrections)
        if image:
            hints["window_jpeg"] = image
        data = json.dumps(hints, ensure_ascii=False).encode() + b"\n" + wav_bytes(audio)
        proc, self.pending = self.pending or self._spawn(), None
        try:
            out, err = proc.communicate(data, timeout=50)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
            raise RuntimeError("Helium timeout") from None
        if proc.returncode:
            # The Rust bridge emits only fixed, content-free error strings.
            raise RuntimeError(err.decode(errors="replace")[:160] or "Helium unavailable")
        return out.decode().strip()


def _messages(root, focused, get, bounds, *, limit=160):
    """Read static text within the window and scroll viewport, newest first."""
    import time
    deadline = time.monotonic() + 0.35
    stack = [(root, bounds(root))]
    fragments = []
    size = 0
    while stack and limit and size < 4000 and time.monotonic() < deadline:
        node, viewport = stack.pop()
        limit -= 1
        if not viewport or node == focused:
            continue
        role = get(node, "AXRole")
        if role in ("AXStaticText", "AXScrollArea"):
            rect = bounds(node)
            if not rect:
                continue
            left, top = max(rect[0], viewport[0]), max(rect[1], viewport[1])
            right, bottom = min(rect[2], viewport[2]), min(rect[3], viewport[3])
            if left >= right or top >= bottom:
                continue
            viewport = (left, top, right, bottom)
        if role == "AXStaticText":
            value = get(node, "AXValue")
            if isinstance(value, str) and value.strip():
                fragments.append(value.strip()[-4000:])
                size += len(value)
        elif role in ("AXWindow", "AXGroup", "AXWebArea", "AXScrollArea",
                      "AXSplitGroup", "AXList", "AXRow", "AXTable", "AXCell"):
            children = get(node, "AXVisibleChildren")
            if children is None:
                children = get(node, "AXChildren")
            if children:
                stack.extend((child, viewport) for child in children[-limit:])
    return "\n".join(reversed(fragments))[-4000:]


def chat_context(pid):
    """Bounded fallback for nested web views. Keep other windows out."""
    try:
        import ApplicationServices as ax

        def get(node, name):
            error, value = ax.AXUIElementCopyAttributeValue(node, name, None)
            return value if error == 0 else None

        def bounds(node):
            pos = get(node, "AXPosition")
            size = get(node, "AXSize")
            if pos is None or size is None:
                return None
            ok, point = ax.AXValueGetValue(pos, ax.kAXValueCGPointType, None)
            valid, dims = ax.AXValueGetValue(size, ax.kAXValueCGSizeType, None)
            if ok and valid:
                return point.x, point.y, point.x + dims.width, point.y + dims.height

        app = ax.AXUIElementCreateApplication(pid)
        focused = get(app, "AXFocusedUIElement")
        if focused is None or get(focused, "AXSubrole") == "AXSecureTextField":
            return ""
        window = get(app, "AXFocusedWindow")
        if window is not None:
            return _messages(window, focused, get, bounds)
    except Exception:
        pass
    return ""


def secure_field(pid):
    """AX provides a positive signal for native secure entry fields."""
    if not pid:
        return False
    try:
        import ApplicationServices as ax
        app = ax.AXUIElementCreateApplication(pid)
        err, field = ax.AXUIElementCopyAttributeValue(app, "AXFocusedUIElement", None)
        if not err and field is not None:
            err, role = ax.AXUIElementCopyAttributeValue(field, "AXSubrole", None)
            return not err and role == "AXSecureTextField"
    except Exception:
        pass
    return False


def current_pid():
    try:
        from AppKit import NSWorkspace
        return NSWorkspace.sharedWorkspace().frontmostApplication().processIdentifier()
    except Exception:
        return None
