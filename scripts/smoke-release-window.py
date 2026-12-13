"""Open a local fixture in the release binary and inspect its native window."""

import argparse
import ctypes
from ctypes import wintypes
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time


MAC_WINDOW_CHECK = """
import CoreGraphics
import Foundation

let pid = Int(CommandLine.arguments.last!)!
let display = CGDisplayBounds(CGMainDisplayID())
let windows = CGWindowListCopyWindowInfo(
    [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
) as? [[String: Any]] ?? []

for window in windows {
    guard window[kCGWindowOwnerPID as String] as? Int == pid,
          window[kCGWindowLayer as String] as? Int == 0,
          let bounds = window[kCGWindowBounds as String] as? [String: Any],
          let frame = CGRect(dictionaryRepresentation: bounds as CFDictionary),
          frame.width >= 640, frame.height >= 420,
          frame.width < display.width, frame.height < display.height else { continue }
    print("Floating macOS window: \\(frame)")
    exit(0)
}
fputs("No floating macOS window found for PID \\(pid) on \\(display)\\n", stderr)
exit(1)
"""


def check_windows_window(pid):
    user32 = ctypes.WinDLL("user32", use_last_error=True)
    user32.SetProcessDPIAware()
    user32.IsWindowVisible.argtypes = [wintypes.HWND]
    user32.IsZoomed.argtypes = [wintypes.HWND]
    user32.IsIconic.argtypes = [wintypes.HWND]
    user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
    user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
    enum_proc = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    user32.EnumWindows.argtypes = [enum_proc, wintypes.LPARAM]
    display_width, display_height = user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)
    floating = []

    @enum_proc
    def visit(hwnd, _):
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value != pid or not user32.IsWindowVisible(hwnd):
            return True
        rect = wintypes.RECT()
        if user32.GetWindowRect(hwnd, ctypes.byref(rect)):
            width, height = rect.right - rect.left, rect.bottom - rect.top
            if (640 <= width < display_width and 420 <= height < display_height
                    and not user32.IsZoomed(hwnd) and not user32.IsIconic(hwnd)):
                floating.append((width, height))
        return True

    user32.EnumWindows(visit, 0)
    if not floating:
        raise RuntimeError(f"No floating Windows window found for PID {pid}")
    print(f"Floating Windows window: {floating[0][0]} × {floating[0][1]}")


def check_release_window(binary, directory, side):
    ready = threading.Event()

    class Fixture(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            if self.path == "/ready":
                ready.set()
                self.send_response(204)
                self.end_headers()
            elif self.path == "/":
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                self.end_headers()
                self.wfile.write(
                    b"<!doctype html><title>Nimble release smoke test</title>"
                    b"<script>fetch('/ready')</script><p>Release window fixture</p>"
                )
            else:
                self.send_error(404)

    directory.mkdir()
    env = dict(os.environ, NIMBLE_PROFILE_DIR=str(directory / "profile"))
    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        args = [str(binary), f"http://127.0.0.1:{server.server_port}/"]
        if side:
            args.append(f"--window-side={side}")
        log_path = directory / "browser.log"
        with log_path.open("wb") as log, subprocess.Popen(
            args, env=env, stdout=log, stderr=subprocess.STDOUT
        ) as process:
            try:
                deadline = time.monotonic() + 45
                while not ready.wait(0.2):
                    if process.poll() is not None or time.monotonic() >= deadline:
                        raise RuntimeError(f"Release page did not execute (exit code: {process.poll()})")
                print(f"WebView loaded the local fixture ({side or 'normal launch'})", flush=True)
                if sys.platform == "darwin":
                    subprocess.run(
                        ["swift", "-e", MAC_WINDOW_CHECK, str(process.pid)], check=True, timeout=90
                    )
                else:
                    check_windows_window(process.pid)
            except Exception:
                print(log_path.read_text(errors="replace"), file=sys.stderr)
                raise
            finally:
                if process.poll() is None:
                    process.terminate()
                    try:
                        process.wait(timeout=8)
                    except subprocess.TimeoutExpired:
                        process.kill()
                        process.wait()
                server.shutdown()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    args = parser.parse_args()
    if sys.platform not in ("darwin", "win32"):
        parser.error("Run this native window check on macOS or Windows")
    with tempfile.TemporaryDirectory(
        prefix="nimble-release-smoke-", ignore_cleanup_errors=True
    ) as directory:
        check_release_window(args.binary.resolve(), Path(directory) / "normal", None)
        check_release_window(args.binary.resolve(), Path(directory) / "side", "left")


if __name__ == "__main__":
    main()
