#!/usr/bin/env bash
# Put everything the Windows installer carries where tauri.bundle.conf.json
# expects it: FFmpeg and the Kokoro voice program next to the app
# (externalBin), the Kokoro model and helpers in kokoro/, and the license
# notices. Usage: stage-windows.sh [release|debug] (default release).
set -euo pipefail
PROFILE="${1:-release}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TAURI="$ROOT/app/src-tauri"
TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT
"$ROOT/packaging/fetch-ffmpeg.sh" "$TMP"
"$ROOT/packaging/fetch-kokoro.sh" "$TMP"
TRIPLE="x86_64-pc-windows-msvc"
if [ "$PROFILE" = release ]; then
  (cd "$ROOT" && cargo build --release -p framehand-kokoro)
else
  (cd "$ROOT" && cargo build -p framehand-kokoro)
fi
mkdir -p "$TAURI/binaries" "$TAURI/bundle-res/licenses"
cp "$TMP/ffmpeg.exe" "$TAURI/binaries/ffmpeg-$TRIPLE.exe"
cp "$TMP/ffprobe.exe" "$TAURI/binaries/ffprobe-$TRIPLE.exe"
cp "$ROOT/target/$PROFILE/framehand-kokoro.exe" "$TAURI/binaries/framehand-kokoro-$TRIPLE.exe"
cp -r "$TMP/licenses/"* "$TAURI/bundle-res/licenses/"
rm -rf "$TAURI/bundle-res/kokoro"
cp -r "$TMP/kokoro" "$TAURI/bundle-res/kokoro"
cp "$ROOT/LICENSE" "$TAURI/bundle-res/licenses/Framehand-LICENSE.txt"
# The same files for the zip build.
mkdir -p "$ROOT/target/sidecars"
cp "$TMP/ffmpeg.exe" "$TMP/ffprobe.exe" "$ROOT/target/sidecars/"
cp -r "$TMP/licenses" "$ROOT/target/sidecars/"
rm -rf "$ROOT/target/sidecars/kokoro"
cp -r "$TMP/kokoro" "$ROOT/target/sidecars/kokoro"
echo "staged"
