#!/usr/bin/env python3
"""Capture native webview engine runtime and build evidence for release qualification.

Portable across Linux (WebKitGTK 4.1), Windows (WebView2 Evergreen), and macOS (WKWebView)
using Python standard library only.

Usage:
    python3 scripts/engine-version.py --output engine-evidence.json
"""

from __future__ import annotations

import argparse
import ctypes
import ctypes.util
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import subprocess
import sys
from typing import Any

TRACKED_BINDINGS = (
    "tauri",
    "tauri-runtime",
    "tauri-runtime-wry",
    "tauri-plugin-updater",
    "wry",
    "tao",
    "webkit2gtk",
    "webkit2gtk-sys",
    "javascriptcore-rs",
    "javascriptcore-rs-sys",
    "soup3",
    "soup3-sys",
    "gtk",
    "webview2-com",
    "webview2-com-sys",
    "objc2-web-kit",
)

WEBVIEW2_EVERGREEN_GUID = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"


def _run_cmd(cmd: list[str], timeout: int = 10) -> str | None:
    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    if proc.returncode != 0:
        return None
    out = proc.stdout.strip()
    return out or None


def read_cargo_lock_bindings(cargo_lock_path: Path) -> dict[str, str]:
    """Extract tracked binding versions from src-tauri/Cargo.lock."""
    if not cargo_lock_path.is_file():
        return {}
    raw = cargo_lock_path.read_bytes()
    packages: list[dict[str, Any]] = []
    try:
        import tomllib  # Python 3.11+

        parsed = tomllib.loads(raw.decode("utf-8"))
        packages = parsed.get("package", [])
    except ImportError:
        # Lightweight fallback for Python 3.9/3.10
        text = raw.decode("utf-8")
        for block in text.split("[[package]]")[1:]:
            name_m = re.search(r'^name\s*=\s*"([^"]+)"', block, re.M)
            ver_m = re.search(r'^version\s*=\s*"([^"]+)"', block, re.M)
            if name_m and ver_m:
                packages.append({"name": name_m.group(1), "version": ver_m.group(1)})

    found: dict[str, str] = {}
    wanted = set(TRACKED_BINDINGS)
    for pkg in packages:
        name = pkg.get("name")
        version = pkg.get("version")
        if isinstance(name, str) and isinstance(version, str) and name in wanted:
            found[name] = version
    return {k: found[k] for k in TRACKED_BINDINGS if k in found}


def read_app_version(cargo_toml_path: Path) -> str | None:
    if not cargo_toml_path.is_file():
        return None
    text = cargo_toml_path.read_text(encoding="utf-8")
    in_pkg = False
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            in_pkg = stripped == "[package]"
            continue
        if in_pkg:
            m = re.match(r'^version\s*=\s*"([^"]+)"', stripped)
            if m:
                return m.group(1)
    return None


def read_windows_webview_mode(tauri_conf_path: Path) -> dict[str, Any] | None:
    if not tauri_conf_path.is_file():
        return None
    try:
        data = json.loads(tauri_conf_path.read_text(encoding="utf-8"))
        mode = data.get("bundle", {}).get("windows", {}).get("webviewInstallMode")
        return mode if isinstance(mode, dict) else None
    except (OSError, json.JSONDecodeError):
        return None


def parse_os_release(text: str) -> dict[str, str]:
    result: dict[str, str] = {}
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, val = line.split("=", 1)
        result[key.strip()] = val.strip().strip('"').strip("'")
    return result


def collect_linux_evidence() -> dict[str, Any]:
    """Query native libwebkit2gtk-4.1 symbols and installed distro packages."""
    evidence: dict[str, Any] = {
        "engine": "WebKitGTK 4.1",
        "update_channel": "OS distribution security updates (keep enabled)",
        "runtime_version": None,
        "detection_method": None,
        "shared_library": None,
        "installed_packages": {},
        "pkg_config_version": None,
        "os_release": {},
        "errors": [],
    }

    os_release_path = Path("/etc/os-release")
    if os_release_path.is_file():
        parsed = parse_os_release(os_release_path.read_text(encoding="utf-8", errors="replace"))
        for key in ("NAME", "PRETTY_NAME", "ID", "VERSION_ID", "BUILD_ID"):
            if key in parsed:
                evidence["os_release"][key] = parsed[key]

    lib_candidates = []
    found = ctypes.util.find_library("webkit2gtk-4.1")
    if found:
        lib_candidates.append(found)
    lib_candidates.extend(["libwebkit2gtk-4.1.so.0", "libwebkit2gtk-4.1.so"])

    loaded_name = None
    for candidate in dict.fromkeys(lib_candidates):
        try:
            lib = ctypes.CDLL(candidate)
            lib.webkit_get_major_version.restype = ctypes.c_uint
            lib.webkit_get_minor_version.restype = ctypes.c_uint
            lib.webkit_get_micro_version.restype = ctypes.c_uint
            major = lib.webkit_get_major_version()
            minor = lib.webkit_get_minor_version()
            micro = lib.webkit_get_micro_version()
            evidence["runtime_version"] = f"{major}.{minor}.{micro}"
            evidence["detection_method"] = "ctypes:webkit_get_{major,minor,micro}_version"
            loaded_name = candidate
            break
        except (OSError, AttributeError) as exc:
            evidence["errors"].append(f"{candidate}: {exc}")

    if loaded_name:
        evidence["errors"] = []
        resolved_path = loaded_name
        maps_path = Path("/proc/self/maps")
        if maps_path.is_file():
            for line in maps_path.read_text(encoding="utf-8", errors="replace").splitlines():
                if "libwebkit2gtk-4.1.so" in line:
                    parts = line.split(None, 5)
                    if len(parts) == 6:
                        resolved_path = parts[5].strip()
                        break
        evidence["shared_library"] = resolved_path

    pkg_checks = {
        "dpkg": ["dpkg-query", "-W", "-f=${Package} ${Version}\n", "libwebkit2gtk-4.1-0"],
        "pacman": ["pacman", "-Q", "webkit2gtk-4.1"],
        "rpm": ["rpm", "-q", "webkit2gtk4.1"],
    }
    for mgr, cmd in pkg_checks.items():
        out = _run_cmd(cmd)
        if out:
            evidence["installed_packages"][mgr] = out

    pkg_cfg = _run_cmd(["pkg-config", "--modversion", "webkit2gtk-4.1"])
    if pkg_cfg:
        evidence["pkg_config_version"] = pkg_cfg

    return evidence


def _query_webview2_loader_version(binary_path: Path | None = None) -> str | None:
    """Try WebView2Loader.dll GetAvailableCoreWebView2BrowserVersionString when on Windows."""
    candidates: list[str] = []
    if binary_path is not None:
        sibling = binary_path.parent / "WebView2Loader.dll"
        if sibling.is_file():
            candidates.append(str(sibling))
    candidates.append("WebView2Loader.dll")

    for dll_path in candidates:
        try:
            loader = ctypes.windll.LoadLibrary(dll_path)  # type: ignore[attr-defined]
            ole32 = ctypes.windll.ole32  # type: ignore[attr-defined]
            func = loader.GetAvailableCoreWebView2BrowserVersionString
            func.argtypes = [ctypes.c_wchar_p, ctypes.POINTER(ctypes.c_wchar_p)]
            func.restype = ctypes.c_long
            ver_ptr = ctypes.c_wchar_p()
            hr = func(None, ctypes.byref(ver_ptr))
            if hr == 0 and ver_ptr.value:
                val = ver_ptr.value
                ole32.CoTaskMemFree(ver_ptr)
                return val
        except (OSError, AttributeError):
            continue
    return None


def collect_windows_evidence(
    binary_path: Path | None = None,
    tauri_conf_path: Path | None = None,
) -> dict[str, Any]:
    """Query WebView2 Evergreen native API / EdgeUpdate registry and Windows build info."""
    evidence: dict[str, Any] = {
        "engine": "Microsoft Edge WebView2 Evergreen Runtime",
        "update_channel": "WebView2 Evergreen automatic updates (keep enabled)",
        "runtime_version": None,
        "detection_method": None,
        "evergreen_installs": [],
        "webview_install_mode": read_windows_webview_mode(tauri_conf_path) if tauri_conf_path else None,
        "os_build": {},
        "errors": [],
    }

    loader_ver = _query_webview2_loader_version(binary_path)
    if loader_ver:
        evidence["runtime_version"] = loader_ver
        evidence["detection_method"] = "WebView2Loader.dll:GetAvailableCoreWebView2BrowserVersionString"

    try:
        import winreg  # type: ignore[import-not-found]

        reg_targets = [
            ("HKLM", winreg.HKEY_LOCAL_MACHINE, rf"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_EVERGREEN_GUID}"),
            ("HKLM", winreg.HKEY_LOCAL_MACHINE, rf"SOFTWARE\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_EVERGREEN_GUID}"),
            ("HKCU", winreg.HKEY_CURRENT_USER, rf"Software\Microsoft\EdgeUpdate\Clients\{WEBVIEW2_EVERGREEN_GUID}"),
        ]
        for hive_name, hive, subkey in reg_targets:
            try:
                with winreg.OpenKey(hive, subkey) as key:
                    pv, _ = winreg.QueryValueEx(key, "pv")
                    entry: dict[str, Any] = {"registry_key": f"{hive_name}\\{subkey}", "version": str(pv)}
                    for extra in ("name", "location"):
                        try:
                            val, _ = winreg.QueryValueEx(key, extra)
                            entry[extra] = str(val)
                        except OSError:
                            pass
                    if pv and str(pv) != "0.0.0.0":
                        evidence["evergreen_installs"].append(entry)
                        if not evidence["runtime_version"]:
                            evidence["runtime_version"] = str(pv)
                            evidence["detection_method"] = f"winreg:{hive_name}\\EdgeUpdate"
            except OSError:
                continue

        try:
            with winreg.OpenKey(
                winreg.HKEY_LOCAL_MACHINE,
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            ) as key:
                for field in ("ProductName", "DisplayVersion", "CurrentBuildNumber", "UBR"):
                    try:
                        val, _ = winreg.QueryValueEx(key, field)
                        evidence["os_build"][field] = str(val)
                    except OSError:
                        pass
        except OSError as exc:
            evidence["errors"].append(f"CurrentVersion registry query failed: {exc}")
    except ImportError as exc:
        evidence["errors"].append(f"winreg unavailable: {exc}")

    if not evidence["runtime_version"]:
        evidence["errors"].append("WebView2 Evergreen Runtime not detected via loader API or EdgeUpdate registry.")
    return evidence


def _read_plist(path: Path) -> dict[str, Any] | None:
    if not path.is_file():
        return None
    try:
        with path.open("rb") as fh:
            data = plistlib.load(fh)
        return data if isinstance(data, dict) else None
    except (OSError, plistlib.InvalidFileException, ValueError):
        return None


def parse_sw_vers(text: str) -> dict[str, str]:
    info: dict[str, str] = {}
    for line in text.splitlines():
        if ":" in line:
            k, v = line.split(":", 1)
            info[k.strip()] = v.strip()
    return info


def collect_macos_evidence(
    webkit_plist_paths: tuple[Path, ...] = (
        Path("/System/Library/Frameworks/WebKit.framework/Versions/A/Resources/Info.plist"),
        Path("/System/Library/Frameworks/WebKit.framework/Resources/Info.plist"),
    ),
    jsc_plist_path: Path = Path(
        "/System/Library/Frameworks/JavaScriptCore.framework/Versions/A/Resources/Info.plist"
    ),
    safari_plist_path: Path = Path("/Applications/Safari.app/Contents/Info.plist"),
    system_version_plist: Path = Path("/System/Library/CoreServices/SystemVersion.plist"),
) -> dict[str, Any]:
    """Query macOS system WebKit.framework Info.plist and sw_vers build evidence."""
    evidence: dict[str, Any] = {
        "engine": "Apple WKWebView (system WebKit.framework)",
        "update_channel": "macOS Software Update and Background Security Improvements (keep enabled)",
        "runtime_version": None,
        "detection_method": None,
        "webkit_framework": {},
        "javascriptcore_framework": {},
        "safari_app": {},
        "os_build": {},
        "errors": [],
    }

    for plist_path in webkit_plist_paths:
        data = _read_plist(plist_path)
        if data:
            bundle_ver = data.get("CFBundleVersion")
            short_ver = data.get("CFBundleShortVersionString")
            evidence["webkit_framework"] = {
                "plist": str(plist_path),
                "CFBundleShortVersionString": str(short_ver) if short_ver is not None else None,
                "CFBundleVersion": str(bundle_ver) if bundle_ver is not None else None,
            }
            chosen = bundle_ver or short_ver
            if chosen:
                evidence["runtime_version"] = str(chosen)
                evidence["detection_method"] = f"plist:{plist_path}"
                break

    jsc = _read_plist(jsc_plist_path)
    if jsc:
        evidence["javascriptcore_framework"] = {
            "CFBundleShortVersionString": jsc.get("CFBundleShortVersionString"),
            "CFBundleVersion": jsc.get("CFBundleVersion"),
        }

    safari = _read_plist(safari_plist_path)
    if safari:
        evidence["safari_app"] = {
            "CFBundleShortVersionString": safari.get("CFBundleShortVersionString"),
            "CFBundleVersion": safari.get("CFBundleVersion"),
        }

    sw_out = _run_cmd(["sw_vers"])
    if sw_out:
        evidence["os_build"].update(parse_sw_vers(sw_out))
    sys_plist = _read_plist(system_version_plist)
    if sys_plist:
        for field in ("ProductName", "ProductVersion", "ProductBuildVersion", "ProductVersionExtra"):
            if field in sys_plist and field not in evidence["os_build"]:
                evidence["os_build"][field] = str(sys_plist[field])

    if not evidence["runtime_version"]:
        evidence["errors"].append("WebKit.framework Info.plist not found or missing version keys.")
    return evidence


def collect_binary_evidence(binary_path: Path, os_family: str) -> dict[str, Any]:
    resolved = binary_path.resolve()
    if not resolved.is_file():
        return {"path": str(resolved), "exists": False}
    digest = hashlib.sha256()
    with resolved.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            digest.update(chunk)
    info: dict[str, Any] = {
        "path": str(resolved),
        "exists": True,
        "size_bytes": resolved.stat().st_size,
        "sha256": digest.hexdigest(),
    }
    if os_family == "linux":
        ldd_out = _run_cmd(["ldd", str(resolved)])
        if ldd_out:
            info["webkit_linkage"] = [
                line.strip() for line in ldd_out.splitlines() if "webkit2gtk" in line
            ]
    return info


def detect_os_family(sys_platform: str | None = None) -> str:
    plat = (sys_platform or sys.platform).lower()
    if plat.startswith("linux"):
        return "linux"
    if plat in ("win32", "cygwin", "msys"):
        return "windows"
    if plat == "darwin":
        return "macos"
    return plat


def capture_evidence(
    repo_root: Path,
    binary_path: Path | None = None,
    os_family: str | None = None,
) -> dict[str, Any]:
    family = os_family or detect_os_family()
    cargo_lock = repo_root / "src-tauri" / "Cargo.lock"
    cargo_toml = repo_root / "src-tauri" / "Cargo.toml"
    tauri_conf = repo_root / "src-tauri" / "tauri.conf.json"

    if family == "linux":
        runtime = collect_linux_evidence()
    elif family == "windows":
        runtime = collect_windows_evidence(binary_path=binary_path, tauri_conf_path=tauri_conf)
    elif family == "macos":
        runtime = collect_macos_evidence()
    else:
        runtime = {
            "engine": "unknown",
            "runtime_version": None,
            "detection_method": None,
            "errors": [f"Unsupported OS family: {family}"],
        }

    git_commit = _run_cmd(["git", "-C", str(repo_root), "rev-parse", "HEAD"])

    payload: dict[str, Any] = {
        "schema_version": 1,
        "captured_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "os_family": family,
        "host": {
            "platform": platform.platform(),
            "system": platform.system(),
            "release": platform.release(),
            "machine": platform.machine(),
            "python_version": platform.python_version(),
        },
        "app_version": read_app_version(cargo_toml),
        "git_commit": git_commit,
        "cargo_lock_bindings": read_cargo_lock_bindings(cargo_lock),
        "runtime": runtime,
    }
    if binary_path is not None:
        payload["binary"] = collect_binary_evidence(binary_path, family)
    return payload


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Capture native webview engine runtime and build evidence."
    )
    parser.add_argument(
        "--output",
        help="Write JSON evidence to FILE (omit or use '-' for stdout).",
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Path to Nimble repository root.",
    )
    parser.add_argument(
        "--binary",
        type=Path,
        help="Optional release executable to hash and inspect for engine linkage.",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Exit non-zero if native runtime version could not be detected.",
    )
    args = parser.parse_args(argv)

    evidence = capture_evidence(repo_root=args.repo_root, binary_path=args.binary)
    rendered = json.dumps(evidence, indent=2, sort_keys=False) + "\n"

    if args.output and args.output != "-":
        out_path = Path(args.output)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        out_path.write_text(rendered, encoding="utf-8")
    else:
        sys.stdout.write(rendered)

    if args.check and not evidence["runtime"].get("runtime_version"):
        sys.stderr.write("ERROR: Native webview runtime version could not be detected.\n")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
