"""Offline tests for Phase 11 static analysis (CodeQL), SARIF gate, and sanitizer automation."""

import json
import os
import re
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CHECK_SARIF = ROOT / "scripts/check-sarif.py"
RUN_SANITIZERS = ROOT / "scripts/run-sanitizers.sh"
CODEQL_WF = ROOT / ".github/workflows/codeql.yml"
CODEQL_CFG = ROOT / ".github/codeql/codeql-config.yml"
SANITIZERS_WF = ROOT / ".github/workflows/sanitizers.yml"
RELEASE_WF = ROOT / ".github/workflows/release.yml"


def _write_sarif(directory: Path, name: str, payload: dict) -> Path:
    path = directory / name
    path.write_text(json.dumps(payload), encoding="utf-8")
    return path


def _codeql_sarif(
    results: list[dict],
    rules: list[dict] | None = None,
    *,
    invocations: list[dict] | None = None,
) -> dict:
    run: dict = {
        "tool": {
            "driver": {
                "name": "CodeQL",
                "rules": rules or [],
            }
        },
        "results": results,
    }
    if invocations is not None:
        run["invocations"] = invocations
    return {"version": "2.1.0", "runs": [run]}


class SarifGateTests(unittest.TestCase):
    def _run_gate(self, target: Path, *extra_args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(CHECK_SARIF), str(target), *extra_args],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_passes_on_legitimate_zero_result_codeql_reports(self):
        with tempfile.TemporaryDirectory() as tmp:
            sarif_dir = Path(tmp)
            _write_sarif(
                sarif_dir,
                "rust.sarif",
                _codeql_sarif(
                    [],
                    invocations=[
                        {
                            "executionSuccessful": True,
                            "toolExecutionNotifications": [
                                {"level": "note", "message": {"text": "Extraction completed"}},
                                {"level": "warning", "message": {"text": "Minor diagnostic"}},
                            ],
                        }
                    ],
                ),
            )
            _write_sarif(sarif_dir, "python.sarif", _codeql_sarif([]))
            res = self._run_gate(sarif_dir)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn("2 run(s) parsed, 0 unsuppressed finding(s), 0 blocking", res.stdout)
            self.assertIn("PASSED: Zero blocking CodeQL findings.", res.stdout)

    def test_passes_on_low_severity_note_and_approved_suppressions(self):
        with tempfile.TemporaryDirectory() as tmp:
            sarif_dir = Path(tmp)
            rules = [
                {
                    "id": "js/informational-note",
                    "defaultConfiguration": {"level": "note"},
                    "properties": {"security-severity": "2.0"},
                },
                {
                    "id": "rust/suppressed-in-source",
                    "defaultConfiguration": {"level": "error"},
                    "properties": {"security-severity": "8.0"},
                },
                {
                    "id": "cpp/suppressed-external",
                    "defaultConfiguration": {"level": "error"},
                    "properties": {"security-severity": "9.0"},
                },
            ]
            results = [
                {
                    "ruleId": "js/informational-note",
                    "level": "note",
                    "message": {"text": "Synthetic informational note"},
                },
                {
                    "ruleId": "rust/suppressed-in-source",
                    "level": "error",
                    "suppressions": [{"kind": "inSource", "status": "accepted"}],
                    "message": {"text": "Approved in-source suppression"},
                },
                {
                    "ruleId": "cpp/suppressed-external",
                    "level": "error",
                    "suppressions": [{"kind": "external", "status": "accepted"}],
                    "message": {"text": "Approved external suppression"},
                },
            ]
            _write_sarif(
                sarif_dir,
                "js.sarif",
                _codeql_sarif(results, rules, invocations=[{"executionSuccessful": True}]),
            )
            res = self._run_gate(sarif_dir)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn(
                "1 unsuppressed finding(s), 0 blocking (2 approved suppression(s), 0 unapproved suppression(s))",
                res.stdout,
            )

    def test_unapproved_suppressions_follow_normal_severity(self):
        blocking_cases = [
            ("rejected error", "error", "8.0", [{"kind": "external", "status": "rejected"}]),
            ("underReview warning", "warning", "5.0", [{"kind": "external", "status": "underReview"}]),
            ("inSource without status", "error", "7.5", [{"kind": "inSource"}]),
            ("external without status", "warning", "4.0", [{"kind": "external"}]),
            ("rejected high-sev note", "note", "6.5", [{"kind": "external", "status": "rejected"}]),
        ]
        for label, level, sev, suppressions in blocking_cases:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                sarif_dir = Path(tmp)
                rule = {
                    "id": "sec/unapproved-test",
                    "defaultConfiguration": {"level": level},
                    "properties": {"security-severity": sev},
                }
                result = {
                    "ruleId": "sec/unapproved-test",
                    "suppressions": suppressions,
                    "message": {"text": "Synthetic finding"},
                }
                _write_sarif(
                    sarif_dir,
                    "out.sarif",
                    _codeql_sarif([result], [rule], invocations=[{"executionSuccessful": True}]),
                )
                res = self._run_gate(sarif_dir)
                self.assertEqual(res.returncode, 1, f"{label} must block with exit 1")
                self.assertIn("1 unapproved suppression(s)", res.stdout)
                self.assertIn("unapproved-suppression", res.stdout)

        # Low-severity note with underReview suppression stays unsuppressed & non-blocking.
        with tempfile.TemporaryDirectory() as tmp:
            sarif_dir = Path(tmp)
            rule = {
                "id": "sec/low-note",
                "defaultConfiguration": {"level": "note"},
                "properties": {"security-severity": "2.0"},
            }
            result = {
                "ruleId": "sec/low-note",
                "suppressions": [{"kind": "external", "status": "underReview"}],
                "message": {"text": "Synthetic low note"},
            }
            _write_sarif(
                sarif_dir,
                "out.sarif",
                _codeql_sarif([result], [rule], invocations=[{"executionSuccessful": True}]),
            )
            res = self._run_gate(sarif_dir)
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn("1 unsuppressed finding(s), 0 blocking", res.stdout)
            self.assertIn("1 unapproved suppression(s)", res.stdout)

    def test_severity_and_level_default_inheritance(self):
        cases = [
            (
                "inherits default error",
                [{"id": "r/err", "defaultConfiguration": {"level": "error"}}],
                [{"ruleId": "r/err"}],
                1,
            ),
            (
                "inherits default warning",
                [{"id": "r/warn", "defaultConfiguration": {"level": "warning"}}],
                [{"ruleId": "r/warn"}],
                1,
            ),
            (
                "inherits default note without high severity",
                [{"id": "r/note", "defaultConfiguration": {"level": "note"}}],
                [{"ruleId": "r/note"}],
                0,
            ),
            (
                "inherits default note with threshold security-severity 4.0",
                [
                    {
                        "id": "r/note-med",
                        "defaultConfiguration": {"level": "note"},
                        "properties": {"security-severity": "4.0"},
                    }
                ],
                [{"ruleId": "r/note-med"}],
                1,
            ),
            (
                "defaults to warning when both result and rule omit level",
                [{"id": "r/no-default"}],
                [{"ruleId": "r/no-default"}],
                1,
            ),
            (
                "ruleIndex inherits rule default note (passing)",
                [
                    {
                        "id": "r/idx-low",
                        "defaultConfiguration": {"level": "note"},
                        "properties": {"security-severity": "1.5"},
                    }
                ],
                [{"ruleIndex": 0}],
                0,
            ),
            (
                "ruleIndex inherits rule default error (blocking)",
                [{"id": "r/idx-err", "defaultConfiguration": {"level": "error"}}],
                [{"ruleIndex": 0}],
                1,
            ),
            (
                "explicit result level overrides rule default note",
                [{"id": "r/override", "defaultConfiguration": {"level": "note"}}],
                [{"ruleId": "r/override", "level": "error"}],
                1,
            ),
            (
                "result properties security-severity triggers block",
                [{"id": "r/res-sev", "defaultConfiguration": {"level": "note"}}],
                [{"ruleId": "r/res-sev", "properties": {"security-severity": "5.5"}}],
                1,
            ),
        ]
        for label, rules, results, expected_rc in cases:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                sarif_dir = Path(tmp)
                _write_sarif(
                    sarif_dir,
                    "inherit.sarif",
                    _codeql_sarif(results, rules, invocations=[{"executionSuccessful": True}]),
                )
                res = self._run_gate(sarif_dir)
                self.assertEqual(
                    res.returncode,
                    expected_rc,
                    f"{label}: expected rc={expected_rc}, got {res.returncode} (stderr={res.stderr})",
                )

    def test_rejects_malformed_or_failed_incomplete_runs(self):
        with tempfile.TemporaryDirectory() as tmp:
            empty_dir = Path(tmp) / "empty"
            empty_dir.mkdir()
            self.assertEqual(self._run_gate(empty_dir).returncode, 2)
            self.assertEqual(self._run_gate(Path(tmp) / "does-not-exist").returncode, 2)

            bad_json_dir = Path(tmp) / "bad-json"
            bad_json_dir.mkdir()
            (bad_json_dir / "broken.sarif").write_text("{not valid json", encoding="utf-8")
            self.assertEqual(self._run_gate(bad_json_dir).returncode, 2)

        malformed_payloads: list[tuple[str, dict]] = [
            ("wrong version", {"version": "1.0.0", "runs": []}),
            ("empty runs", {"version": "2.1.0", "runs": []}),
            ("non-object run", {"version": "2.1.0", "runs": ["bad"]}),
            ("missing tool", {"version": "2.1.0", "runs": [{"results": []}]}),
            ("null tool", {"version": "2.1.0", "runs": [{"tool": None, "results": []}]}),
            ("missing driver", {"version": "2.1.0", "runs": [{"tool": {}, "results": []}]}),
            (
                "empty driver name",
                {"version": "2.1.0", "runs": [{"tool": {"driver": {"name": " "}}, "results": []}]},
            ),
            (
                "missing results key",
                {"version": "2.1.0", "runs": [{"tool": {"driver": {"name": "CodeQL"}}}]},
            ),
            (
                "null results",
                {
                    "version": "2.1.0",
                    "runs": [{"tool": {"driver": {"name": "CodeQL"}}, "results": None}],
                },
            ),
            (
                "non-list results",
                {
                    "version": "2.1.0",
                    "runs": [{"tool": {"driver": {"name": "CodeQL"}}, "results": {}}],
                },
            ),
            (
                "non-object result entry string",
                _codeql_sarif(["not-an-object"]),  # type: ignore[list-item]
            ),
            (
                "non-object result entry null",
                _codeql_sarif([None]),  # type: ignore[list-item]
            ),
            (
                "null invocations",
                {
                    "version": "2.1.0",
                    "runs": [
                        {
                            "tool": {"driver": {"name": "CodeQL"}},
                            "invocations": None,
                            "results": [],
                        }
                    ],
                },
            ),
            (
                "empty invocations list",
                _codeql_sarif([], invocations=[]),
            ),
            (
                "invocation missing executionSuccessful",
                _codeql_sarif([], invocations=[{}]),
            ),
            (
                "unsuccessful invocation",
                _codeql_sarif([], invocations=[{"executionSuccessful": False}]),
            ),
            (
                "non-bool executionSuccessful",
                _codeql_sarif([], invocations=[{"executionSuccessful": 1}]),
            ),
            (
                "non-zero exitCode",
                _codeql_sarif([], invocations=[{"executionSuccessful": True, "exitCode": 1}]),
            ),
            (
                "toolExecutionNotifications error",
                _codeql_sarif(
                    [],
                    invocations=[
                        {
                            "executionSuccessful": True,
                            "toolExecutionNotifications": [
                                {"level": "error", "message": {"text": "Extractor failed"}}
                            ],
                        }
                    ],
                ),
            ),
            (
                "toolConfigurationNotifications error",
                _codeql_sarif(
                    [],
                    invocations=[
                        {
                            "executionSuccessful": True,
                            "toolConfigurationNotifications": [
                                {"level": "error", "message": {"text": "Invalid query pack"}}
                            ],
                        }
                    ],
                ),
            ),
            (
                "malformed suppressions non-list",
                _codeql_sarif([{"ruleId": "r/1", "suppressions": "inSource"}]),
            ),
            (
                "malformed suppression entry non-dict",
                _codeql_sarif([{"ruleId": "r/1", "suppressions": ["inSource"]}]),
            ),
            (
                "malformed suppression missing kind",
                _codeql_sarif([{"ruleId": "r/1", "suppressions": [{"status": "accepted"}]}]),
            ),
            (
                "malformed suppression invalid status",
                _codeql_sarif(
                    [{"ruleId": "r/1", "suppressions": [{"kind": "external", "status": "approved"}]}]
                ),
            ),
            (
                "invalid result level",
                _codeql_sarif([{"ruleId": "r/1", "level": "critical"}]),
            ),
            (
                "invalid security-severity NaN",
                _codeql_sarif(
                    [{"ruleId": "r/1"}],
                    [{"id": "r/1", "properties": {"security-severity": "NaN"}}],
                ),
            ),
            (
                "out-of-range security-severity",
                _codeql_sarif(
                    [{"ruleId": "r/1"}],
                    [{"id": "r/1", "properties": {"security-severity": "11.5"}}],
                ),
            ),
        ]

        for label, payload in malformed_payloads:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as tmp:
                sarif_dir = Path(tmp)
                _write_sarif(sarif_dir, "bad.sarif", payload)
                res = self._run_gate(sarif_dir)
                self.assertEqual(
                    res.returncode,
                    2,
                    f"{label} must fail closed with exit 2 (got {res.returncode}, stdout={res.stdout})",
                )

    def test_safe_logs_omit_raw_messages_paths_and_workflow_commands(self):
        with tempfile.TemporaryDirectory() as tmp:
            sarif_dir = Path(tmp)
            payload = _codeql_sarif(
                [
                    {
                        "ruleId": "js/test::error::injected\n::add-mask::secret",
                        "level": "error",
                        "message": {
                            "text": "SYNTHETIC_MESSAGE_CANARY ::error::forged-command"
                        },
                        "locations": [
                            {
                                "physicalLocation": {
                                    "artifactLocation": {
                                        "uri": "src-tauri/src/synthetic_canary_path.rs"
                                    },
                                    "region": {"startLine": 42},
                                }
                            }
                        ],
                    }
                ],
                invocations=[{"executionSuccessful": True}],
            )
            _write_sarif(sarif_dir, "canary.sarif", payload)
            res = self._run_gate(sarif_dir)
            self.assertEqual(res.returncode, 1)
            combined = res.stdout + "\n" + res.stderr
            for forbidden in (
                "SYNTHETIC_MESSAGE_CANARY",
                "synthetic_canary_path.rs",
                "::error::",
                "::add-mask::",
                "::",
            ):
                self.assertNotIn(forbidden, combined)
            self.assertIn("docs/testing-and-verification.md", res.stderr)


class SanitizerScriptRegressionTests(unittest.TestCase):
    def _make_executable(self, directory: Path, name: str, content: str) -> Path:
        path = directory / name
        path.write_text(content, encoding="utf-8")
        path.chmod(path.stat().st_mode | stat.S_IXUSR)
        return path

    def _invoke_require_symbol(
        self, nm_script: Path, bin_path: Path, sym: str, label: str
    ) -> subprocess.CompletedProcess[str]:
        env = os.environ.copy()
        env["NM"] = str(nm_script)
        cmd = (
            f'source "{RUN_SANITIZERS}" && '
            f'require_symbol "{bin_path}" "{sym}" "{label}"'
        )
        return subprocess.run(
            ["bash", "-euo", "pipefail", "-c", cmd],
            capture_output=True,
            text=True,
            env=env,
            check=False,
        )

    def test_require_symbol_handles_large_stream_without_sigpipe(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            dummy_bin = tmp_path / "dummy_rust_bin"
            dummy_bin.write_bytes(b"ELF")
            # Emit >10 MB of symbols with the match on line 1; piping to `grep -q`
            # under `set -o pipefail` would fail with SIGPIPE (141).
            fake_nm = self._make_executable(
                tmp_path,
                "fake-nm",
                (
                    "#!/usr/bin/env python3\n"
                    "import sys\n"
                    "sys.stdout.write('                 U __asan_init\\n')\n"
                    "line = '0000000000001000 T _ZN10nimble_lib12synthetic_symE\\n'\n"
                    "sys.stdout.write(line * 200000)\n"
                ),
            )
            res = self._invoke_require_symbol(fake_nm, dummy_bin, "__asan_init", "Large Rust ASan")
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn("Verified instrumentation (Large Rust ASan): matched /__asan_init/", res.stdout)

    def test_require_symbol_falls_back_to_defined_symbols_on_large_stream(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            dummy_bin = tmp_path / "dummy_tsan_bin"
            dummy_bin.write_bytes(b"ELF")
            fake_nm = self._make_executable(
                tmp_path,
                "fake-nm",
                (
                    "#!/usr/bin/env python3\n"
                    "import sys\n"
                    "line = '0000000000002000 T _ZN10nimble_lib9other_symE\\n'\n"
                    "if '-u' in sys.argv[1:]:\n"
                    "    sys.stdout.write(line * 100000)\n"
                    "else:\n"
                    "    sys.stdout.write('0000000000000010 T __tsan_init\\n')\n"
                    "    sys.stdout.write(line * 100000)\n"
                ),
            )
            res = self._invoke_require_symbol(fake_nm, dummy_bin, "__tsan_init", "Large Rust TSan")
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn("Verified instrumentation (Large Rust TSan): matched /__tsan_init/", res.stdout)

    def test_require_symbol_fails_on_missing_symbol(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            dummy_bin = tmp_path / "uninstrumented_bin"
            dummy_bin.write_bytes(b"ELF")
            fake_nm = self._make_executable(
                tmp_path,
                "fake-nm",
                (
                    "#!/usr/bin/env python3\n"
                    "import sys\n"
                    "sys.stdout.write('0000000000001000 T main\\n' * 1000)\n"
                ),
            )
            res = self._invoke_require_symbol(fake_nm, dummy_bin, "__asan_init", "Missing ASan")
            self.assertEqual(res.returncode, 1)
            self.assertIn("missing from Missing ASan", res.stderr)

    def test_require_symbol_preserves_nm_tool_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            dummy_bin = tmp_path / "corrupt_bin"
            dummy_bin.write_bytes(b"BAD")
            fake_nm = self._make_executable(
                tmp_path,
                "fake-nm",
                (
                    "#!/usr/bin/env bash\n"
                    "echo 'synthetic nm failure: file format not recognized' >&2\n"
                    "exit 42\n"
                ),
            )
            res = self._invoke_require_symbol(fake_nm, dummy_bin, "__asan_init", "Corrupt binary")
            self.assertEqual(res.returncode, 42)
            self.assertIn("synthetic nm failure: file format not recognized", res.stderr)
            self.assertIn("failed (exit 42)", res.stderr)

    def test_require_symbol_fails_on_unreadable_binary(self):
        with tempfile.TemporaryDirectory() as tmp:
            missing_bin = Path(tmp) / "does-not-exist"
            res = self._invoke_require_symbol(Path("nm"), missing_bin, "__asan_init", "Missing file")
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("not readable", res.stderr)

    def test_rust_asan_filter_matches_scope_and_reclaims_target_dirs(self):
        script = RUN_SANITIZERS.read_text(encoding="utf-8")
        self.assertIn("-- phase11_ ipc_validation:: security:: navigation:: updater::", script)
        self.assertIn('rm -rf -- "$asan_target"', script)
        self.assertIn('rm -rf -- "$tsan_target"', script)
        self.assertIn("CARGO_INCREMENTAL=0", script)
        self.assertNotRegex(script, r"nm\b.*\|.*grep")


class Phase11WorkflowAndIsolationTests(unittest.TestCase):
    def test_codeql_workflow_is_read_only_pinned_no_public_sarif_upload_and_covers_all_languages(self):
        wf = CODEQL_WF.read_text(encoding="utf-8")
        cfg = CODEQL_CFG.read_text(encoding="utf-8")

        self.assertRegex(wf, r"(?m)^permissions: \{\}$")
        self.assertNotIn(": write", wf, "CodeQL workflow must stay strictly read-only")
        self.assertIn("upload: never", wf)
        self.assertNotIn("upload-artifact", wf, "Public CI must not upload raw SARIF artifacts")
        self.assertIn("python3 scripts/check-sarif.py sarif-results", wf)
        self.assertIn("config-file: ./.github/codeql/codeql-config.yml", wf)
        self.assertIn("uses: security-extended", cfg)

        for lang in ("javascript-typescript", "rust", "c-cpp", "python"):
            self.assertIn(f"language: {lang}", wf)

        # Manual C build must include GStreamer WebRTC headers to analyze procname.c ICE code.
        self.assertIn("src-tauri/webext/procname.c", wf)
        self.assertIn("-DNIMBLE_HAS_GST_WEBRTC=1", wf)
        self.assertIn("gstreamer-webrtc-1.0", wf)

        # External actions pinned to full 40-hex commit SHAs.
        uses = re.findall(r"(?m)^ *(?:- )?uses: *([^\s#]+)", wf)
        self.assertTrue(uses)
        for action in uses:
            self.assertRegex(action, r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")

    def test_sanitizers_workflow_is_read_only_pinned_disk_isolated_and_isolated_from_release(self):
        wf = SANITIZERS_WF.read_text(encoding="utf-8")
        release = RELEASE_WF.read_text(encoding="utf-8")
        cargo_toml = (ROOT / "src-tauri/Cargo.toml").read_text(encoding="utf-8")
        build_rs = (ROOT / "src-tauri/build.rs").read_text(encoding="utf-8")

        self.assertRegex(wf, r"(?m)^permissions: \{\}$")
        self.assertNotIn(": write", wf)
        self.assertIn("bash scripts/run-sanitizers.sh c", wf)
        self.assertIn("suite: [rust-asan, rust-tsan]", wf)
        self.assertIn('bash scripts/run-sanitizers.sh "${{ matrix.suite }}"', wf)
        self.assertIn('toolchain: "nightly-2026-12-20"', wf)
        self.assertIn("components: rust-src", wf)

        # External actions pinned to full 40-hex commit SHAs.
        uses = re.findall(r"(?m)^ *(?:- )?uses: *([^\s#]+)", wf)
        self.assertTrue(uses)
        for action in uses:
            self.assertRegex(action, r"^[\w.-]+/[\w./-]+@[0-9a-f]{40}$")

        # Release workflow, Cargo.toml, and build.rs must remain isolated from sanitizers.
        for forbidden in ("-fsanitize=", "sanitizer=", "run-sanitizers.sh"):
            self.assertNotIn(forbidden, release)
            self.assertNotIn(forbidden, cargo_toml)
            self.assertNotIn(forbidden, build_rs)
