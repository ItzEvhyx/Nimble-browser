#!/usr/bin/env python3
"""Validate CodeQL SARIF 2.1.0 outputs and fail CI on security findings.

Used alongside `github/codeql-action/analyze` with `upload: never` so pull
requests and branch checks can run CodeQL with strictly read-only token
permissions (`contents: read`, `actions: read`) and enforce a hard gate without
requesting `security-events: write` or publishing raw SARIF artifacts/details
to public CI logs.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import sys
from collections import Counter
from pathlib import Path
from typing import Any


FAIL_LEVELS = {"error", "warning"}
VALID_RESULT_LEVELS = {"error", "warning", "note", "none"}
VALID_SUPPRESSION_KINDS = {"inSource", "external"}
VALID_SUPPRESSION_STATUSES = {"accepted", "underReview", "rejected"}
_SAFE_TOKEN_RE = re.compile(r"[^A-Za-z0-9._/@+-]")
_CONTROL_CHARS_RE = re.compile(r"[\x00-\x1f\x7f]+")


def _sanitize_for_log(value: Any, *, fallback: str = "unknown", max_len: int = 128) -> str:
    """Return a single-line ASCII token safe for public CI logs.

    Strips control characters and colons so untrusted SARIF fields cannot emit
    newlines, ANSI sequences, or GitHub Actions workflow commands (`::...`).
    """
    if not isinstance(value, str):
        return fallback
    cleaned = _SAFE_TOKEN_RE.sub("_", value.strip()).strip("_")
    if not cleaned:
        return fallback
    return cleaned[:max_len]


def _sanitize_error(exc: Exception) -> str:
    text = _CONTROL_CHARS_RE.sub(" ", str(exc))
    text = text.replace("::", ": :")
    return text.strip()[:300]


def _extract_rules(
    run: dict[str, Any], file_label: str, run_idx: int
) -> tuple[dict[str, dict[str, Any]], list[dict[str, Any]]]:
    tool = run.get("tool")
    if not isinstance(tool, dict):
        raise ValueError(f"{file_label} run {run_idx} is missing a valid tool object")

    driver = tool.get("driver")
    if not isinstance(driver, dict):
        raise ValueError(f"{file_label} run {run_idx} is missing a valid tool.driver object")

    driver_name = driver.get("name")
    if not isinstance(driver_name, str) or not driver_name.strip():
        raise ValueError(f"{file_label} run {run_idx} is missing a valid tool.driver.name")

    rules_by_id: dict[str, dict[str, Any]] = {}
    driver_rules: list[dict[str, Any]] = []

    raw_driver_rules = driver.get("rules")
    if raw_driver_rules is not None:
        if not isinstance(raw_driver_rules, list):
            raise ValueError(f"{file_label} run {run_idx} has malformed tool.driver.rules")
        for rule in raw_driver_rules:
            if not isinstance(rule, dict):
                raise ValueError(
                    f"{file_label} run {run_idx} contains a non-object entry in tool.driver.rules"
                )
            driver_rules.append(rule)
            rule_id = rule.get("id")
            if isinstance(rule_id, str) and rule_id.strip():
                rules_by_id[rule_id] = rule

    raw_extensions = tool.get("extensions")
    if raw_extensions is not None:
        if not isinstance(raw_extensions, list):
            raise ValueError(f"{file_label} run {run_idx} has malformed tool.extensions")
        for ext in raw_extensions:
            if not isinstance(ext, dict):
                raise ValueError(
                    f"{file_label} run {run_idx} contains a non-object entry in tool.extensions"
                )
            ext_rules = ext.get("rules")
            if ext_rules is None:
                continue
            if not isinstance(ext_rules, list):
                raise ValueError(f"{file_label} run {run_idx} has malformed extension rules")
            for rule in ext_rules:
                if not isinstance(rule, dict):
                    raise ValueError(
                        f"{file_label} run {run_idx} contains a non-object extension rule"
                    )
                rule_id = rule.get("id")
                if isinstance(rule_id, str) and rule_id.strip():
                    rules_by_id[rule_id] = rule

    return rules_by_id, driver_rules


def _validate_invocations(run: dict[str, Any], file_label: str, run_idx: int) -> None:
    if "invocations" not in run:
        return
    invocations = run["invocations"]
    if not isinstance(invocations, list) or not invocations:
        raise ValueError(f"{file_label} run {run_idx} has empty or malformed invocations")

    for inv_idx, inv in enumerate(invocations):
        if not isinstance(inv, dict):
            raise ValueError(
                f"{file_label} run {run_idx} invocation {inv_idx} is not an object"
            )
        if inv.get("executionSuccessful") is not True:
            raise ValueError(
                f"{file_label} run {run_idx} invocation {inv_idx} did not complete successfully"
            )
        if "exitCode" in inv and inv["exitCode"] is not None:
            exit_code = inv["exitCode"]
            if isinstance(exit_code, bool) or not isinstance(exit_code, int) or exit_code != 0:
                raise ValueError(
                    f"{file_label} run {run_idx} invocation {inv_idx} reported a non-zero exitCode"
                )
        for notif_key in ("toolExecutionNotifications", "toolConfigurationNotifications"):
            if notif_key not in inv or inv[notif_key] is None:
                continue
            notifs = inv[notif_key]
            if not isinstance(notifs, list):
                raise ValueError(
                    f"{file_label} run {run_idx} invocation {inv_idx} has malformed {notif_key}"
                )
            for notif in notifs:
                if not isinstance(notif, dict):
                    raise ValueError(
                        f"{file_label} run {run_idx} invocation {inv_idx} contains non-object {notif_key} entry"
                    )
                notif_level = notif.get("level")
                if notif_level is not None:
                    if not isinstance(notif_level, str):
                        raise ValueError(
                            f"{file_label} run {run_idx} invocation {inv_idx} has non-string {notif_key} level"
                        )
                    if notif_level.lower() == "error":
                        raise ValueError(
                            f"{file_label} run {run_idx} invocation {inv_idx} reported a {notif_key} error"
                        )


def _parse_security_severity(
    container: dict[str, Any], file_label: str, context: str
) -> float | None:
    props = container.get("properties")
    if props is None:
        return None
    if not isinstance(props, dict):
        raise ValueError(f"{file_label} has malformed properties in {context}")
    if "security-severity" not in props or props["security-severity"] is None:
        return None
    raw = props["security-severity"]
    if isinstance(raw, bool):
        raise ValueError(f"{file_label} has invalid boolean security-severity in {context}")
    try:
        val = float(raw)
    except (TypeError, ValueError) as exc:
        raise ValueError(f"{file_label} has invalid security-severity in {context}") from exc
    if not math.isfinite(val) or val < 0.0 or val > 10.0:
        raise ValueError(f"{file_label} has out-of-range security-severity in {context}")
    return val


def _evaluate_suppressions(
    result: dict[str, Any], file_label: str, run_idx: int, res_idx: int
) -> tuple[bool, bool]:
    """Return `(is_approved_suppressed, has_unapproved_suppression)`."""
    if "suppressions" not in result:
        return False, False
    suppressions = result["suppressions"]
    if not isinstance(suppressions, list):
        raise ValueError(
            f"{file_label} run {run_idx} result {res_idx} has malformed suppressions list"
        )
    if not suppressions:
        return False, False

    approved = False
    for sup in suppressions:
        if not isinstance(sup, dict):
            raise ValueError(
                f"{file_label} run {run_idx} result {res_idx} contains non-object suppression"
            )
        kind = sup.get("kind")
        if not isinstance(kind, str) or kind not in VALID_SUPPRESSION_KINDS:
            raise ValueError(
                f"{file_label} run {run_idx} result {res_idx} has invalid suppression kind"
            )
        status = sup.get("status")
        if status is not None:
            if not isinstance(status, str) or status not in VALID_SUPPRESSION_STATUSES:
                raise ValueError(
                    f"{file_label} run {run_idx} result {res_idx} has invalid suppression status"
                )
            if status == "accepted":
                approved = True

    return approved, (not approved)


def _resolve_rule(
    result: dict[str, Any],
    rules_by_id: dict[str, dict[str, Any]],
    driver_rules: list[dict[str, Any]],
    file_label: str,
    run_idx: int,
    res_idx: int,
) -> tuple[str, dict[str, Any]]:
    rule_id: str | None = None
    raw_rule_id = result.get("ruleId")
    if raw_rule_id is not None:
        if not isinstance(raw_rule_id, str):
            raise ValueError(f"{file_label} run {run_idx} result {res_idx} has non-string ruleId")
        if raw_rule_id.strip():
            rule_id = raw_rule_id.strip()

    rule_ref = result.get("rule")
    if rule_ref is not None and not isinstance(rule_ref, dict):
        raise ValueError(f"{file_label} run {run_idx} result {res_idx} has malformed rule reference")
    if rule_id is None and isinstance(rule_ref, dict):
        ref_id = rule_ref.get("id")
        if isinstance(ref_id, str) and ref_id.strip():
            rule_id = ref_id.strip()

    rule: dict[str, Any] = rules_by_id.get(rule_id, {}) if rule_id else {}

    if not rule:
        rule_index = result.get("ruleIndex")
        if rule_index is None and isinstance(rule_ref, dict):
            rule_index = rule_ref.get("index")
        if rule_index is not None:
            if isinstance(rule_index, bool) or not isinstance(rule_index, int) or rule_index < 0:
                raise ValueError(
                    f"{file_label} run {run_idx} result {res_idx} has invalid ruleIndex"
                )
            if rule_index >= len(driver_rules):
                raise ValueError(
                    f"{file_label} run {run_idx} result {res_idx} ruleIndex is out of range"
                )
            rule = driver_rules[rule_index]
            if rule_id is None:
                found_id = rule.get("id")
                if isinstance(found_id, str) and found_id.strip():
                    rule_id = found_id.strip()

    return (rule_id or "unknown-rule"), rule


def _resolve_level(
    result: dict[str, Any],
    rule: dict[str, Any],
    file_label: str,
    run_idx: int,
    res_idx: int,
) -> str:
    raw_level = result.get("level")
    if raw_level is not None:
        if not isinstance(raw_level, str) or raw_level.lower() not in VALID_RESULT_LEVELS:
            raise ValueError(f"{file_label} run {run_idx} result {res_idx} has invalid level")
        return raw_level.lower()

    default_cfg = rule.get("defaultConfiguration")
    if default_cfg is not None:
        if not isinstance(default_cfg, dict):
            raise ValueError(
                f"{file_label} run {run_idx} result {res_idx} rule has malformed defaultConfiguration"
            )
        default_level = default_cfg.get("level")
        if default_level is not None:
            if (
                not isinstance(default_level, str)
                or default_level.lower() not in VALID_RESULT_LEVELS
            ):
                raise ValueError(
                    f"{file_label} run {run_idx} result {res_idx} rule has invalid defaultConfiguration.level"
                )
            return default_level.lower()

    # SARIF 2.1.0 §3.27.10 default when both result.level and rule default level are absent.
    return "warning"


def evaluate_sarif_dir(
    sarif_dir: Path,
    *,
    fail_on_severity: float = 4.0,
) -> dict[str, Any]:
    """Validate SARIF 2.1.0 files and return a safe structured evaluation summary."""
    if not math.isfinite(fail_on_severity) or fail_on_severity < 0.0 or fail_on_severity > 10.0:
        raise ValueError("fail_on_severity must be a finite number between 0.0 and 10.0")
    if not sarif_dir.is_dir():
        raise ValueError("SARIF directory does not exist")

    sarif_files = sorted(sarif_dir.rglob("*.sarif"))
    if not sarif_files:
        raise ValueError("No .sarif files found in target directory")

    run_count = 0
    approved_suppressions = 0
    unapproved_suppressions = 0
    all_findings: list[dict[str, Any]] = []
    blocking_findings: list[dict[str, Any]] = []

    for sarif_path in sarif_files:
        file_label = _sanitize_for_log(sarif_path.name, fallback="sarif-file")
        try:
            payload = json.loads(sarif_path.read_text(encoding="utf-8"))
        except json.JSONDecodeError as exc:
            raise ValueError(
                f"Invalid JSON in {file_label} (line {exc.lineno}, col {exc.colno})"
            ) from exc
        except OSError as exc:
            raise ValueError(f"Failed to read {file_label}: {exc.strerror or 'I/O error'}") from exc

        if not isinstance(payload, dict) or payload.get("version") != "2.1.0":
            raise ValueError(f"Unsupported or invalid SARIF version in {file_label}")

        runs = payload.get("runs")
        if not isinstance(runs, list) or not runs:
            raise ValueError(f"{file_label} contains no analysis runs")

        for run_idx, run in enumerate(runs):
            if not isinstance(run, dict):
                raise ValueError(f"Malformed run entry {run_idx} in {file_label}")

            rules_by_id, driver_rules = _extract_rules(run, file_label, run_idx)
            _validate_invocations(run, file_label, run_idx)

            if "results" not in run or not isinstance(run["results"], list):
                raise ValueError(
                    f"{file_label} run {run_idx} is missing an explicit results array"
                )

            run_count += 1
            for res_idx, result in enumerate(run["results"]):
                if not isinstance(result, dict):
                    raise ValueError(
                        f"{file_label} run {run_idx} result {res_idx} is not an object"
                    )

                is_suppressed, has_unapproved = _evaluate_suppressions(
                    result, file_label, run_idx, res_idx
                )
                if is_suppressed:
                    approved_suppressions += 1
                    continue
                if has_unapproved:
                    unapproved_suppressions += 1

                rule_id, rule = _resolve_rule(
                    result, rules_by_id, driver_rules, file_label, run_idx, res_idx
                )
                level = _resolve_level(result, rule, file_label, run_idx, res_idx)

                sec_sev = _parse_security_severity(
                    result, file_label, f"run {run_idx} result {res_idx}"
                )
                if sec_sev is None:
                    sec_sev = _parse_security_severity(
                        rule, file_label, f"run {run_idx} rule metadata"
                    )

                is_blocking = level in FAIL_LEVELS or (
                    sec_sev is not None and sec_sev >= fail_on_severity
                )
                finding = {
                    "file": file_label,
                    "ruleId": _sanitize_for_log(rule_id, fallback="unknown-rule"),
                    "level": level,
                    "securitySeverity": sec_sev,
                    "blocking": is_blocking,
                    "unapprovedSuppression": has_unapproved,
                }
                all_findings.append(finding)
                if is_blocking:
                    blocking_findings.append(finding)

    if run_count == 0:
        raise ValueError("Zero valid CodeQL runs parsed")

    return {
        "runCount": run_count,
        "approvedSuppressions": approved_suppressions,
        "unapprovedSuppressions": unapproved_suppressions,
        "findings": all_findings,
        "blocking": blocking_findings,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Verify CodeQL SARIF 2.1.0 output and fail on security findings."
    )
    parser.add_argument(
        "sarif_dir",
        type=Path,
        help="Directory containing .sarif files written by github/codeql-action/analyze.",
    )
    parser.add_argument(
        "--fail-on-severity",
        type=float,
        default=4.0,
        help="Minimum SARIF security-severity score that fails the check (default: 4.0).",
    )
    args = parser.parse_args(argv)

    try:
        summary = evaluate_sarif_dir(args.sarif_dir, fail_on_severity=args.fail_on_severity)
    except ValueError as exc:
        print(f"ERROR: {_sanitize_error(exc)}", file=sys.stderr)
        return 2

    findings = summary["findings"]
    blocking = summary["blocking"]
    print(
        f"CodeQL SARIF verification: {summary['runCount']} run(s) parsed, "
        f"{len(findings)} unsuppressed finding(s), {len(blocking)} blocking "
        f"({summary['approvedSuppressions']} approved suppression(s), "
        f"{summary['unapprovedSuppressions']} unapproved suppression(s))."
    )

    # Print safe aggregated counts only; never emit raw finding messages, source paths,
    # or unsanitized text into public CI logs.
    grouped: Counter[tuple[str, str, float | None, bool, bool]] = Counter(
        (
            item["ruleId"],
            item["level"],
            item["securitySeverity"],
            item["blocking"],
            item["unapprovedSuppression"],
        )
        for item in findings
    )
    for (rule_id, level, sec_sev, is_blocking, unapproved), count in sorted(
        grouped.items(),
        key=lambda kv: (not kv[0][3], kv[0][0], kv[0][1], kv[0][2] or -1.0, kv[0][4]),
    ):
        sev = f"{sec_sev:.1f}" if sec_sev is not None else "n/a"
        status = "blocking" if is_blocking else "non-blocking"
        note = " unapproved-suppression" if unapproved else ""
        print(
            f"  - rule={rule_id} level={level} security-severity={sev} "
            f"count={count} status={status}{note}"
        )

    if blocking:
        print(
            f"FAILED: {len(blocking)} blocking CodeQL finding(s) detected. "
            "Reproduce and inspect SARIF locally in a private directory "
            "(see docs/testing-and-verification.md); raw SARIF is not uploaded in public CI.",
            file=sys.stderr,
        )
        return 1

    print("PASSED: Zero blocking CodeQL findings.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
