#!/usr/bin/env bash
# build-fast.sh — fast local verification build (NOT a release build).
#
# Uses the release-fast profile (thin LTO, 16 codegen units), a fixed snapshot
# path and a dedicated target directory. A bundled lld is staged under
# .tools/lld but cannot link this Windows-GNU MinGW target directly (see
# docs/BUILD-SPEED.md), so the build keeps the toolchain's default GNU ld.
# The official release artifact is still produced by [profile.release]; do not
# ship binaries built by this script.
set -euo pipefail

TOOLCHAIN="1.100.1-x86_64-pc-windows-gnu"

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Fixed snapshot: HEAD content extracted under one stable absolute path.
# Only this directory is cleared; every other entry under .tools/ is untouched.
SNAP="$REPO/.tools/rc-src"
MARKER="$SNAP/.build-fast-commit"

# Dedicated target dir, kept separate from the official native/target/release-gnu
# so the two profiles never share or poison each other's fingerprints.
export CARGO_TARGET_DIR="$REPO/native/target/release-fast-gnu"

# Local MinGW binutils take precedence on PATH.
#
# lld is staged under .tools/lld/bin/ld.lld.exe (copied from the rustup GNU
# toolchain's rust-lld.exe). Directly substituting it as the rustc linker on
# this Windows-GNU MinGW target does not link: the bundled MinGW CRT startup
# (mainCRTStartup) and atexit remain undefined against rust-lld 23.1.5, so the
# build keeps the toolchain's default GNU ld. The staged lld binary is retained
# for future toolchain/target retries.
export PATH="$REPO/.tools/mingw/mingw64/bin:$PATH"

COMMIT="$(git -C "$REPO" rev-parse HEAD)"
BRANCH="$(git -C "$REPO" rev-parse --abbrev-ref HEAD)"

# Refresh the snapshot only when HEAD changed. Re-extracting resets file mtimes;
# reusing an unchanged snapshot keeps cargo fingerprints valid for the
# cache-hit and incremental runs.
if [ ! -f "$MARKER" ] || [ "$(cat "$MARKER")" != "$COMMIT" ]; then
  rm -rf "$SNAP"
  mkdir -p "$SNAP"
  git -C "$REPO" archive HEAD | tar -x -C "$SNAP"
  echo "$COMMIT" > "$MARKER"
fi

SNAP_UTC="$(date -u +%Y-%m-%dT%H:%M:%S.%3NZ)"

RUN_TAG="${1:-build}"
LOG_DIR="$REPO/.tools/tmp"
mkdir -p "$LOG_DIR"
LOG="$LOG_DIR/build-fast-$RUN_TAG.log"
RECORD="$LOG_DIR/build-fast-$RUN_TAG.record.txt"

cd "$SNAP/native"
START="$(date -u +%s.%N)"
cargo "+$TOOLCHAIN" build --profile release-fast --offline 2>&1 | tee "$LOG"
STATUS="${PIPESTATUS[0]}"
END="$(date -u +%s.%N)"

EXE="$CARGO_TARGET_DIR/release-fast/omnisweep-native.exe"
if [ "$STATUS" -eq 0 ] && [ -f "$EXE" ]; then
  BYTES="$(stat -c '%s' "$EXE")"
  SHA="$(sha256sum "$EXE" | awk '{print $1}')"
else
  BYTES="0"
  SHA="none"
fi

FINISHED_LINE="$(grep -E '^    Finished ' "$LOG" || true)"

{
  echo "commit=$COMMIT"
  echo "branch=$BRANCH"
  echo "snapshot_utc=$SNAP_UTC"
  echo "elapsed_seconds=$(awk -v s="$START" -v e="$END" 'BEGIN { printf "%.3f", e - s }')"
  echo "cargo_status=$STATUS"
  echo "finished_line=$FINISHED_LINE"
  echo "exe=$EXE"
  echo "exe_bytes=$BYTES"
  echo "exe_sha256=$SHA"
} > "$RECORD"

echo "record: $RECORD"
exit "$STATUS"
