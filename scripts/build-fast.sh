#!/usr/bin/env bash
# build-fast.sh — fast local verification build (NOT a release build).
#
# Uses the release-fast profile (thin LTO, 16 codegen units), a fixed snapshot
# path and a dedicated target directory. Default linker is the toolchain's GNU
# ld. Set BUILD_FAST_LLD=1 to route the link through the staged lld via the GCC
# driver (-C link-arg=-fuse-ld=lld); the two modes keep separate target dirs and
# separate records. The official release artifact is still produced by
# [profile.release]; do not ship binaries built by this script.
set -euo pipefail

TOOLCHAIN="1.100.1-x86_64-pc-windows-gnu"

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Fixed snapshot: HEAD content extracted under one stable absolute path.
# Only this directory is cleared; every other entry under .tools/ is untouched.
SNAP="$REPO/.tools/rc-src"
MARKER="$SNAP/.build-fast-commit"

# BUILD_FAST_LLD=1: use the staged lld through the GCC driver, with its own
# dedicated target dir so it never shares fingerprints with the GNU-ld build.
if [ "${BUILD_FAST_LLD:-0}" = "1" ]; then
  export CARGO_TARGET_DIR="$REPO/native/target/release-fast-lld-gnu"
  export RUSTFLAGS="-C link-arg=-fuse-ld=lld"
  export PATH="$REPO/.tools/lld/bin:$REPO/.tools/mingw/mingw64/bin:$PATH"
  LINKER="lld"
  SUFFIX="-lld"
else
  export CARGO_TARGET_DIR="$REPO/native/target/release-fast-gnu"
  export PATH="$REPO/.tools/mingw/mingw64/bin:$PATH"
  unset RUSTFLAGS
  LINKER="gnu-ld"
  SUFFIX=""
fi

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
LOG="$LOG_DIR/build-fast-$RUN_TAG$SUFFIX.log"
RECORD="$LOG_DIR/build-fast-$RUN_TAG$SUFFIX.record.txt"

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
  echo "linker=$LINKER"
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
