"""Build Nimble's reproducible, cross-target CycloneDX dependency inventory.

Include dev/build and optional packages. The OS WebViews and native libraries
come from each target system and are outside this source lockfile inventory.
"""
import base64
import hashlib
import json
import re
import sys
import tomllib
import uuid
from pathlib import Path
from urllib.parse import quote

ROOT = Path(__file__).resolve().parents[1]
CRATES = "registry+https://github.com/rust-lang/crates.io-index"


def component(ecosystem, name, version, algorithm, checksum):
    ref = f"pkg:{ecosystem}/{quote(name)}@{quote(version, safe='')}"
    return {
        "type": "library", "name": name, "version": version,
        "bom-ref": ref, "purl": ref,
        "hashes": [{"alg": algorithm, "content": checksum}],
    }


def build(root):
    npm = json.loads((root / "package.json").read_bytes())
    packages = json.loads((root / "package-lock.json").read_bytes())["packages"]
    manifest = tomllib.loads((root / "src-tauri/Cargo.toml").read_text("utf-8"))
    crates = tomllib.loads((root / "src-tauri/Cargo.lock").read_text("utf-8"))["package"]
    app = npm["name"], npm["version"]
    for data in (packages[""], manifest["package"]):
        if (data["name"], data["version"]) != app:
            raise ValueError("Application version mismatch")

    for group in ("dependencies", "devDependencies", "optionalDependencies"):
        deps = npm.get(group, {})
        if deps != packages[""].get(group, {}):
            raise ValueError(f"Outdated npm lockfile for {group}")
        for name, version in deps.items():
            if version != packages[f"node_modules/{name}"]["version"]:
                raise ValueError(f"Pin the exact npm version of {name}")

    inventory = {}
    for location, data in packages.items():
        if not location:
            continue
        name = location.rsplit("node_modules/", 1)[-1]
        version = data["version"]
        if not data["resolved"].startswith("https://registry.npmjs.org/"):
            raise ValueError(f"Unapproved npm source for {name}")
        algo, encoded = data["integrity"].split("-", 1)
        digest = base64.b64decode(encoded, validate=True)
        if algo != "sha512" or len(digest) != 64:
            raise ValueError(f"Expected SHA-512 integrity for {name}")
        item = component("npm", name, version, "SHA-512", digest.hex())
        if inventory.setdefault(item["purl"], item) != item:
            raise ValueError(f"Conflicting npm hashes for {name}")

    if [(c["name"], c["version"]) for c in crates if "source" not in c] != [app]:
        raise ValueError("Unexpected local Cargo packages")
    for data in crates:
        if "source" not in data:
            continue
        name = data["name"]
        if data["source"] != CRATES or not re.fullmatch("[a-f0-9]{64}", data["checksum"]):
            raise ValueError(f"Expected crates.io package with SHA-256 for {name}")
        item = component("cargo", name, data["version"], "SHA-256", data["checksum"])
        inventory[item["purl"]] = item

    for table in [manifest, *manifest.get("target", {}).values()]:
        for group in ("dependencies", "build-dependencies", "dev-dependencies"):
            for name, spec in table.get(group, {}).items():
                if isinstance(spec, dict):
                    name, spec = spec.get("package", name), spec.get("version", "")
                if not spec.startswith("=") or f"pkg:cargo/{name}@{spec[1:]}" not in inventory:
                    raise ValueError(f"Pin the exact Cargo version of {name}")

    bom = {
        "bomFormat": "CycloneDX", "specVersion": "1.6", "version": 1,
        "metadata": {"component": {
            "type": "application", "name": app[0], "version": app[1],
            "description": "Nimble locked npm and Cargo inputs including optional, build, test and cross-platform dependencies",
        }},
        "components": [inventory[key] for key in sorted(inventory)],
    }
    digest = bytearray(hashlib.sha256(
        json.dumps(bom, sort_keys=True, separators=(",", ":")).encode("utf-8")
    ).digest()[:16])
    digest[6] = (digest[6] & 0x0F) | 0x80
    digest[8] = (digest[8] & 0x3F) | 0x80
    bom["serialNumber"] = f"urn:uuid:{uuid.UUID(bytes=bytes(digest))}"
    return bom


if __name__ == "__main__":
    json.dump(build(ROOT), sys.stdout, indent=2, sort_keys=True)
    print()
