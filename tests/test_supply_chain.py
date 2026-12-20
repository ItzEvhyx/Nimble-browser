"""Offline checks for dependency inventory, CI permissions and publication order."""
import json
import re
import runpy
import shutil
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WORKFLOWS = ROOT / ".github/workflows"
BUILD = runpy.run_path(str(ROOT / "scripts/release-sbom.py"))["build"]


class InventoryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / "src-tauri").mkdir()
        for name in ("package.json", "package-lock.json", "src-tauri/Cargo.toml", "src-tauri/Cargo.lock"):
            shutil.copyfile(ROOT / name, self.root / name)

    def test_reproducible_complete_inventory(self):
        bom = BUILD(self.root)
        self.assertEqual(bom, BUILD(ROOT))
        self.assertEqual(bom["bomFormat"], "CycloneDX")
        self.assertEqual(bom["specVersion"], "1.6")
        self.assertRegex(
            bom["serialNumber"],
            r"^urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-8[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$",
        )
        refs = [c["purl"] for c in bom["components"]]
        self.assertEqual(refs, sorted(set(refs)))
        cargo = tomllib.loads((self.root / "src-tauri/Cargo.lock").read_text())["package"]
        npm = json.loads((self.root / "package-lock.json").read_text())["packages"]
        self.assertEqual(sum(r.startswith("pkg:cargo/") for r in refs), len(cargo) - 1)
        self.assertEqual(sum(r.startswith("pkg:npm/") for r in refs),
                         len({(k.split("node_modules/")[-1], v["version"]) for k, v in npm.items() if k}))
        self.assertTrue(any(r.startswith("pkg:npm/%40tauri-apps/api@") for r in refs))
        for item in bom["components"]:
            digest, = item["hashes"]
            size = {"SHA-256": 64, "SHA-512": 128}[digest["alg"]]
            self.assertRegex(digest["content"], rf"^[0-9a-f]{{{size}}}$")

    def test_reject_unpinned_cargo_dependency(self):
        p = self.root / "src-tauri/Cargo.toml"
        p.write_text(p.read_text().replace('serde_json = "=', 'serde_json = "'))
        with self.assertRaisesRegex(ValueError, "serde_json"):
            BUILD(self.root)

    def test_reject_missing_registry_checksum(self):
        p = self.root / "src-tauri/Cargo.lock"
        p.write_text(re.sub('checksum = "[^"]+"', 'checksum = ""', p.read_text(), count=1))
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            BUILD(self.root)

    def test_reject_range_even_when_npm_root_and_lock_agree(self):
        for file in ("package.json", "package-lock.json"):
            path = self.root / file
            data = json.loads(path.read_text())
            entry = data["packages"][""] if "packages" in data else data
            entry["devDependencies"]["vite"] = "*"
            path.write_text(json.dumps(data))
        with self.assertRaisesRegex(ValueError, "vite"):
            BUILD(self.root)

    def test_reject_unexpected_npm_source_or_bad_integrity(self):
        p = self.root / "package-lock.json"
        original = p.read_text()
        for key, value in (("resolved", "https://example.invalid/pkg"), ("integrity", "sha512-AA==")):
            data = json.loads(original)
            data["packages"]["node_modules/vite"][key] = value
            p.write_text(json.dumps(data))
            with self.assertRaisesRegex(ValueError, "vite"):
                BUILD(self.root)


class WorkflowTests(unittest.TestCase):
    def test_permissions_and_immutable_actions(self):
        for file in WORKFLOWS.glob("*.y*ml"):
            s = file.read_text()
            self.assertRegex(s, r"(?m)^permissions: \{\}$", file.name)
            uses = re.findall(r"(?m)^ *(?:- )?uses: *([^\s#]+)", s)
            self.assertTrue(uses, file.name)
            for action in uses:
                if not action.startswith("./"):
                    self.assertRegex(action, r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$", file.name)
            self.assertEqual(s.count("actions/checkout@"), s.count("persist-credentials: false"))
            for job in re.split(r"(?m)^  (?=[\w-]+:\n)", s.split("\njobs:\n")[1]):
                allowed = {"publish-release": {"contents", "attestations", "id-token"},
                           "monitor-engines": {"issues"}}.get(job.split(":")[0], set())
                writes = set(re.findall(r"(?m)^ +([\w-]+): write$", job))
                self.assertEqual(writes, allowed, file.name)

    def test_scans_gate_production_builds(self):
        scan = (WORKFLOWS / "supply-chain.yml").read_text()
        release = (WORKFLOWS / "release.yml").read_text()
        self.assertIn("fetch-depth: 0", scan)
        self.assertIn("bash scripts/check-supply-chain.sh", scan)
        self.assertIn("uses: ./.github/workflows/supply-chain.yml", release)
        self.assertIn("release-config-audit:\n    needs: [supply-chain]", release)
        self.assertIn("needs: [release-config-audit]", release.split("\n  build-release:", 1)[1])
        checks = (ROOT / "scripts/check-supply-chain.sh").read_text()
        for flag in ("--redact=100", "--all --full-history", "npm audit", "cargo-audit", "sha256sum --check"):
            self.assertIn(flag, checks)

    def test_unsigned_label_is_data_only(self):
        s = (WORKFLOWS / "release.yml").read_text()
        self.assertIn("INPUT_TAG: ${{ inputs.tag }}", s)
        self.assertEqual(s.count("inputs.tag"), 1)
        self.assertNotIn("steps.label.outputs", s)
        self.assertIn('LABEL="$INPUT_TAG"', s)

    def test_attest_only_after_verification_and_before_publication(self):
        publish = (WORKFLOWS / "release.yml").read_text().split("\n  publish-release:", 1)[1]
        order = ["release-sbom.py > artifacts/nimble.cdx.json", "generate-checksums",
                 "verify-release", "cmp - artifacts/nimble.cdx.json", "uses: actions/attest@",
                 "subject-path: 'artifacts/*'", "sbom-path: artifacts/nimble.cdx.json",
                 "uses: softprops/action-gh-release@"]
        offsets = [publish.index(token) for token in order]
        self.assertEqual(offsets, sorted(offsets))
        self.assertEqual(publish.count("uses: actions/attest@"), 2)
        self.assertNotIn("continue-on-error", publish)
