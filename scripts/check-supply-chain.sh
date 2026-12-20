#!/usr/bin/env bash
# Linux x86_64. Use disposable binaries, never runner-global installs.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [[ $(git rev-parse --is-shallow-repository) != false ]]; then
  echo "A complete checkout is required for the history scan." >&2
  exit 1
fi
umask 077
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

# Digest pins come from the respective publishers' GitHub release metadata.
install_scanner() {
  local url=$1 digest=$2 member=$3
  local archive="$work/${member##*/}.tar.gz"
  curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
    --retry 2 --max-time 120 "$url" --output "$archive"
  printf '%s  %s\n' "$digest" "$archive" | sha256sum --check --strict
  tar -xOzf "$archive" "$member" > "$work/${member##*/}"
  chmod 700 "$work/${member##*/}"
}

install_scanner https://github.com/gitleaks/gitleaks/releases/download/v8.30.1/gitleaks_8.30.1_linux_x64.tar.gz \
  551f6fc83ea457d62a0d98237cbad105af8d557003051f41f3e7ca7b3f2470eb gitleaks
install_scanner https://github.com/rustsec/rustsec/releases/download/cargo-audit/v0.23.0/cargo-audit-x86_64-unknown-linux-musl-v0.23.0.tgz \
  4f01c74ed84b2dffd0b1d37012a62cdf2a92c96e25bdf8eec7fcc0d4d3eb7811 \
  cargo-audit-x86_64-unknown-linux-musl-v0.23.0/cargo-audit

# Scan the source snapshot separately so uncommitted, non-ignored files and
# unchanged lines of a merge are covered without traversing build directories.
mkdir "$work/snapshot"
git ls-files --cached --others --exclude-standard -z | tar --null -T - -cf - | tar -xf - -C "$work/snapshot"
scan_flags=(--redact=100 --config .gitleaks.toml --no-banner --ignore-gitleaks-allow)
# Gitleaks can skip entire files with global path allowlists. Require detection
# of a different synthetic value in a path that contains reviewed fixtures.
mkdir -p "$work/control/src-tauri/src"
printf 'let real_key = "%s";\n' "$(printf 'fedcba9876543210%.0s' {1..4})" \
  > "$work/control/src-tauri/src/passwords.rs"
status=0
"$work/gitleaks" dir "${scan_flags[@]}" --exit-code 23 "$work/control" >"$work/control.log" 2>&1 || status=$?
if [[ $status != 23 ]]; then
  echo "Gitleaks failed the detection control. Review the scanner and allowlists." >&2
  exit 1
fi
"$work/gitleaks" git "${scan_flags[@]}" --log-opts='--all --full-history -m' .
"$work/gitleaks" dir "${scan_flags[@]}" "$work/snapshot"
git log --all --format=%B | "$work/gitleaks" stdin "${scan_flags[@]}"
git for-each-ref --format='%(contents)' refs/tags | "$work/gitleaks" stdin "${scan_flags[@]}"
npm audit --audit-level=low --ignore-scripts
"$work/cargo-audit" audit --file src-tauri/Cargo.lock --deny yanked --deny unsound --db "$work/advisory-db"
