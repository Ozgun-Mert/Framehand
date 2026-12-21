#!/usr/bin/env bash
# Put everything the Windows installer carries where tauri.bundle.conf.json
# expects it: FFmpeg next to the app (externalBin) and the license notices.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TAURI="$ROOT/app/src-tauri"
TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT
"$ROOT/packaging/fetch-ffmpeg.sh" "$TMP"
TRIPLE="x86_64-pc-windows-msvc"
mkdir -p "$TAURI/binaries" "$TAURI/bundle-res/licenses"
cp "$TMP/ffmpeg.exe" "$TAURI/binaries/ffmpeg-$TRIPLE.exe"
cp "$TMP/ffprobe.exe" "$TAURI/binaries/ffprobe-$TRIPLE.exe"
cp -r "$TMP/licenses/ffmpeg" "$TAURI/bundle-res/licenses/"
cp "$ROOT/LICENSE" "$TAURI/bundle-res/licenses/Framehand-LICENSE.txt"
# The same files for the zip build.
mkdir -p "$ROOT/target/sidecars"
cp "$TMP/ffmpeg.exe" "$TMP/ffprobe.exe" "$ROOT/target/sidecars/"
cp -r "$TMP/licenses" "$ROOT/target/sidecars/"
echo "staged"
