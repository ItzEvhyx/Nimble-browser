#!/usr/bin/env bash
# Phase 11 sanitizer build & test automation for Nimble-owned native code.
#
# Usage:
#   bash scripts/run-sanitizers.sh c          # Linux C web extension (ASan+UBSan+LSan & TSan)
#   bash scripts/run-sanitizers.sh rust-asan  # Rust native ASan tests (requires nightly)
#   bash scripts/run-sanitizers.sh rust-tsan  # Rust native TSan tests (requires nightly + rust-src)
#   bash scripts/run-sanitizers.sh rust       # Sequential Rust ASan (cleaned up) then Rust TSan
#   bash scripts/run-sanitizers.sh all        # Both C and Rust sanitizers
#
# Production release profile (`src-tauri/Cargo.toml`), `src-tauri/build.rs`, and
# `.github/workflows/release.yml` are never modified by this script; all sanitizer
# builds run inside isolated temporary directories and delete each Rust target
# directory immediately after its suite finishes so ASan and TSan artifacts are
# never retained concurrently on disk.

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORK_DIR=""

init_work_dir() {
  if [[ -z "$WORK_DIR" ]]; then
    local tmp_base="${SANITIZER_TMPDIR:-${RUNNER_TEMP:-${TMPDIR:-/tmp}}}"
    WORK_DIR="$(mktemp -d "$tmp_base/nimble-san-XXXXXX")"
    trap 'if [[ -n "${WORK_DIR:-}" ]]; then rm -rf -- "$WORK_DIR"; fi' EXIT
  fi
}

require_symbol() {
  local bin="$1"
  local sym="$2"
  local label="$3"
  local nm_bin="${NM:-nm}"

  if ! command -v "$nm_bin" >/dev/null 2>&1; then
    echo "ERROR: Symbol inspection tool '$nm_bin' not found while verifying $label" >&2
    return 1
  fi
  if [[ ! -r "$bin" ]]; then
    echo "ERROR: Binary not readable for $label: $bin" >&2
    return 1
  fi

  # Write nm output to a temporary file instead of piping into `grep -q` so
  # large Rust symbol tables never fail with SIGPIPE under `set -o pipefail`,
  # and so real `nm` exit codes and stderr diagnostics are preserved.
  local tmp_base="${WORK_DIR:-${SANITIZER_TMPDIR:-${RUNNER_TEMP:-${TMPDIR:-/tmp}}}}"
  local sym_file err_file
  sym_file="$(mktemp "$tmp_base/nimble-nm-syms-XXXXXX")"
  err_file="$(mktemp "$tmp_base/nimble-nm-err-XXXXXX")"

  local matched=0
  local flag rc
  for flag in "-u" ""; do
    : > "$sym_file"
    : > "$err_file"
    rc=0
    if [[ -n "$flag" ]]; then
      "$nm_bin" "$flag" "$bin" >"$sym_file" 2>"$err_file" || rc=$?
    else
      "$nm_bin" "$bin" >"$sym_file" 2>"$err_file" || rc=$?
    fi
    if [[ "$rc" -ne 0 ]]; then
      echo "ERROR: '$nm_bin${flag:+ $flag}' failed (exit $rc) while inspecting $label ($bin)" >&2
      if [[ -s "$err_file" ]]; then
        cat "$err_file" >&2
      fi
      rm -f -- "$sym_file" "$err_file"
      return "$rc"
    fi
    if grep -Eq -- "$sym" "$sym_file"; then
      matched=1
      break
    fi
  done

  rm -f -- "$sym_file" "$err_file"

  if [[ "$matched" -ne 1 ]]; then
    echo "ERROR: Expected sanitizer instrumentation symbol ($sym) missing from $label ($bin)" >&2
    return 1
  fi
  echo "Verified instrumentation ($label): matched /$sym/"
}

find_test_binary() {
  local search_dir="$1"
  local prefix="$2"
  local candidate
  local found=""

  shopt -s nullglob
  for candidate in "$search_dir/deps/${prefix}-"* "$search_dir/${prefix}-"*; do
    if [[ -f "$candidate" && -x "$candidate" && "$candidate" != *.d && "$candidate" != *.so && "$candidate" != *.rlib ]]; then
      found="$candidate"
      break
    fi
  done
  shopt -u nullglob

  if [[ -z "$found" && -d "$search_dir" ]]; then
    found="$(
      find "$search_dir" -type f -perm -u+x -name "${prefix}-*" \
        ! -name "*.d" ! -name "*.so" ! -name "*.rlib" ! -name "*.rmeta" \
        | sort | head -n 1
    )"
  fi

  if [[ -z "$found" ]]; then
    echo "ERROR: Could not locate compiled test binary matching ${prefix}-* in $search_dir" >&2
    return 1
  fi
  printf '%s\n' "$found"
}

run_c_sanitizers() {
  init_work_dir
  echo "=== C WebExtension Sanitizers (src-tauri/webext/procname.c) ==="
  local cc_bin="${CC:-gcc}"
  if ! command -v "$cc_bin" >/dev/null 2>&1; then
    echo "ERROR: C compiler '$cc_bin' not found" >&2
    exit 1
  fi
  if ! pkg-config --exists webkit2gtk-4.1 gstreamer-webrtc-1.0; then
    echo "ERROR: pkg-config headers for webkit2gtk-4.1 and gstreamer-webrtc-1.0 are required" >&2
    exit 1
  fi

  local -a cflags
  # shellcheck disable=SC2207
  cflags=($(pkg-config --cflags webkit2gtk-4.1 gstreamer-webrtc-1.0))

  # 1. ASan + UBSan + LSan standalone harness
  local asan_bin="$WORK_DIR/test_procname_asan"
  "$cc_bin" \
    -fsanitize=address,undefined \
    -fno-sanitize-recover=all \
    -fno-omit-frame-pointer \
    -g -O1 -Wall -Wextra -Werror \
    -Wno-unused-function \
    -DNIMBLE_HAS_GST_WEBRTC=1 \
    "${cflags[@]}" \
    "$ROOT/tests/c/test_procname_sanitizers.c" \
    -o "$asan_bin" \
    -ldl -lpthread

  require_symbol "$asan_bin" '__asan_init' 'C ASan'
  require_symbol "$asan_bin" '__ubsan_handle_' 'C UBSan'

  ASAN_OPTIONS="detect_leaks=1:halt_on_error=1:abort_on_error=1" \
  UBSAN_OPTIONS="print_stacktrace=1:halt_on_error=1" \
    "$asan_bin"

  # 2. Verify production shared library compiles cleanly with ASan+UBSan (isolated from target/)
  local asan_so="$WORK_DIR/libnimble_procname_asan.so"
  "$cc_bin" \
    -shared -fPIC \
    -fsanitize=address,undefined \
    -fno-sanitize-recover=all \
    -fno-omit-frame-pointer \
    -g -O1 -Wall -Werror \
    -DNIMBLE_HAS_GST_WEBRTC=1 \
    "${cflags[@]}" \
    "$ROOT/src-tauri/webext/procname.c" \
    -o "$asan_so" \
    -ldl
  require_symbol "$asan_so" '__asan_init' 'C shared library ASan'

  # 3. Separate ThreadSanitizer harness
  local tsan_bin="$WORK_DIR/test_procname_tsan"
  "$cc_bin" \
    -fsanitize=thread \
    -fno-omit-frame-pointer \
    -g -O1 -Wall -Wextra -Werror \
    -Wno-unused-function \
    -DNIMBLE_HAS_GST_WEBRTC=1 \
    "${cflags[@]}" \
    "$ROOT/tests/c/test_procname_sanitizers.c" \
    -o "$tsan_bin" \
    -ldl -lpthread

  require_symbol "$tsan_bin" '__tsan_init' 'C TSan'

  TSAN_OPTIONS="halt_on_error=1:second_deadlock_stack=1" \
    "$tsan_bin"

  echo "PASSED: C ASan+UBSan+LSan and TSan suites succeeded."
}

verify_rust_nightly() {
  local -a toolchain_arg=()
  if [[ -n "${RUST_SANITIZER_TOOLCHAIN:-}" ]]; then
    toolchain_arg=("+${RUST_SANITIZER_TOOLCHAIN}")
  fi

  local rustc_ver
  if ! rustc_ver="$(rustc "${toolchain_arg[@]}" --version 2>&1)"; then
    echo "ERROR: Rust sanitizer toolchain unavailable: $rustc_ver" >&2
    exit 1
  fi
  if [[ "$rustc_ver" != *nightly* ]]; then
    echo "ERROR: Rust -Z sanitizer requires a nightly rustc toolchain (got: $rustc_ver)." >&2
    echo "Set RUST_SANITIZER_TOOLCHAIN=nightly-YYYY-MM-DD (with rust-src component) or run via .github/workflows/sanitizers.yml." >&2
    exit 1
  fi
  echo "Using Rust toolchain: $rustc_ver"
}

run_rust_asan() {
  init_work_dir
  echo "=== Rust ASan (isolated target dir, nightly required) ==="
  verify_rust_nightly

  local -a toolchain_arg=()
  if [[ -n "${RUST_SANITIZER_TOOLCHAIN:-}" ]]; then
    toolchain_arg=("+${RUST_SANITIZER_TOOLCHAIN}")
  fi

  local target_triple="x86_64-unknown-linux-gnu"
  local cargo_jobs="${CARGO_BUILD_JOBS:-1}"
  local asan_target="$WORK_DIR/target-asan"

  echo "--- Building Rust ASan integration test binary ---"
  CARGO_TARGET_DIR="$asan_target" \
  CARGO_BUILD_JOBS="$cargo_jobs" \
  CARGO_INCREMENTAL=0 \
  RUSTFLAGS="-Z sanitizer=address" \
    cargo "${toolchain_arg[@]}" test \
      --manifest-path "$ROOT/src-tauri/Cargo.toml" \
      --locked \
      --target "$target_triple" \
      --test phase11_service_and_ipc_contracts \
      --no-run

  local asan_test_bin
  asan_test_bin="$(find_test_binary "$asan_target/$target_triple/debug" 'phase11_service_and_ipc_contracts')"
  require_symbol "$asan_test_bin" '__asan_init' 'Rust ASan integration test binary'

  # System GTK/GLib/OpenSSL shared libraries loaded transitively by Tauri are uninstrumented,
  # so LSan is disabled on the Rust binary while ASan heap/stack/UAF/OOB detection remains active.
  CARGO_TARGET_DIR="$asan_target" \
  CARGO_BUILD_JOBS="$cargo_jobs" \
  CARGO_INCREMENTAL=0 \
  RUSTFLAGS="-Z sanitizer=address" \
  ASAN_OPTIONS="detect_leaks=0:halt_on_error=1:abort_on_error=1" \
    cargo "${toolchain_arg[@]}" test \
      --manifest-path "$ROOT/src-tauri/Cargo.toml" \
      --locked \
      --target "$target_triple" \
      --test phase11_service_and_ipc_contracts \
      -- --nocapture

  echo "--- Building & running Rust ASan focused library suites (phase11_, ipc_validation, security, navigation, updater) ---"
  CARGO_TARGET_DIR="$asan_target" \
  CARGO_BUILD_JOBS="$cargo_jobs" \
  CARGO_INCREMENTAL=0 \
  RUSTFLAGS="-Z sanitizer=address" \
    cargo "${toolchain_arg[@]}" test \
      --manifest-path "$ROOT/src-tauri/Cargo.toml" \
      --locked \
      --target "$target_triple" \
      --lib \
      --no-run

  local asan_lib_bin
  asan_lib_bin="$(find_test_binary "$asan_target/$target_triple/debug" 'nimble_lib')"
  require_symbol "$asan_lib_bin" '__asan_init' 'Rust ASan library test binary'

  CARGO_TARGET_DIR="$asan_target" \
  CARGO_BUILD_JOBS="$cargo_jobs" \
  CARGO_INCREMENTAL=0 \
  RUSTFLAGS="-Z sanitizer=address" \
  ASAN_OPTIONS="detect_leaks=0:halt_on_error=1:abort_on_error=1" \
    cargo "${toolchain_arg[@]}" test \
      --manifest-path "$ROOT/src-tauri/Cargo.toml" \
      --locked \
      --target "$target_triple" \
      --lib \
      -- phase11_ ipc_validation:: security:: navigation:: updater::

  # Immediately reclaim disk space before any subsequent sanitizer build.
  rm -rf -- "$asan_target"
  echo "PASSED: Rust ASan suites succeeded."
}

run_rust_tsan() {
  init_work_dir
  echo "=== Rust TSan (isolated target dir, nightly + rust-src required) ==="
  verify_rust_nightly

  local -a toolchain_arg=()
  if [[ -n "${RUST_SANITIZER_TOOLCHAIN:-}" ]]; then
    toolchain_arg=("+${RUST_SANITIZER_TOOLCHAIN}")
  fi

  local target_triple="x86_64-unknown-linux-gnu"
  local cargo_jobs="${CARGO_BUILD_JOBS:-1}"
  local tsan_target="$WORK_DIR/target-tsan"

  echo "--- Building Rust TSan integration test binary (-Z build-std) ---"
  CARGO_TARGET_DIR="$tsan_target" \
  CARGO_BUILD_JOBS="$cargo_jobs" \
  CARGO_INCREMENTAL=0 \
  RUSTFLAGS="-Z sanitizer=thread" \
    cargo "${toolchain_arg[@]}" test \
      -Z build-std \
      --manifest-path "$ROOT/src-tauri/Cargo.toml" \
      --locked \
      --target "$target_triple" \
      --test phase11_service_and_ipc_contracts \
      --no-run

  local tsan_test_bin
  tsan_test_bin="$(find_test_binary "$tsan_target/$target_triple/debug" 'phase11_service_and_ipc_contracts')"
  require_symbol "$tsan_test_bin" '__tsan_init' 'Rust TSan integration test binary'

  CARGO_TARGET_DIR="$tsan_target" \
  CARGO_BUILD_JOBS="$cargo_jobs" \
  CARGO_INCREMENTAL=0 \
  RUSTFLAGS="-Z sanitizer=thread" \
  TSAN_OPTIONS="halt_on_error=1:second_deadlock_stack=1" \
    cargo "${toolchain_arg[@]}" test \
      -Z build-std \
      --manifest-path "$ROOT/src-tauri/Cargo.toml" \
      --locked \
      --target "$target_triple" \
      --test phase11_service_and_ipc_contracts \
      -- --nocapture

  rm -rf -- "$tsan_target"
  echo "PASSED: Rust TSan suite succeeded."
}

run_rust_sanitizers() {
  run_rust_asan
  run_rust_tsan
  echo "PASSED: Rust ASan and TSan suites succeeded."
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
  MODE="${1:-c}"
  case "$MODE" in
    c)
      run_c_sanitizers
      ;;
    rust-asan)
      run_rust_asan
      ;;
    rust-tsan)
      run_rust_tsan
      ;;
    rust)
      run_rust_sanitizers
      ;;
    all)
      run_c_sanitizers
      run_rust_sanitizers
      ;;
    *)
      echo "Usage: $0 {c|rust-asan|rust-tsan|rust|all}" >&2
      exit 2
      ;;
  esac
fi
