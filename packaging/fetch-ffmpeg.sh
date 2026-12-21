#!/usr/bin/env bash
# Fetch the FFmpeg sidecar for the Windows build (plan P12, RULES 19).
#
# FFmpeg doesn't publish Windows binaries itself; ffmpeg.org's download page
# points to the gyan.dev builds, which Gyan also publishes on GitHub
# (GyanD/codexffmpeg). We take one pinned release and check it against the
# SHA-256 pinned in checksums.sha256 before using it.
#
# Usage: fetch-ffmpeg.sh <out-dir>
# Puts ffmpeg.exe, ffprobe.exe and the GPL notice files in <out-dir>.
set -euo pipefail

VERSION="9.1"
NAME="ffmpeg-${VERSION}-essentials_build"
URL="https://github.com/GyanD/codexffmpeg/releases/download/${VERSION}/${NAME}.zip"
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="${1:?usage: fetch-ffmpeg.sh <out-dir>}"
TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT

echo "Downloading $URL"
curl -fsSL --retry 3 -o "$TMP/$NAME.zip" "$URL"
actual="$(sha256sum "$TMP/$NAME.zip" | cut -d' ' -f1)"
# Cross-check with the checksum gyan.dev publishes on its own site.
if published="$(curl -fsSL --retry 2 "https://www.gyan.dev/ffmpeg/builds/packages/${NAME}.zip.sha256" 2>/dev/null)"; then
  published="$(echo "$published" | tr -d '[:space:]' | cut -c1-64)"
  echo "gyan.dev publishes $published"
  if [ "$published" != "$actual" ]; then
    echo "error: the download doesn't match gyan.dev's published checksum" >&2
    exit 1
  fi
else
  echo "note: couldn't read gyan.dev's checksum; relying on the pinned one"
fi
expected="$(awk -v f="$NAME.zip" '$2 == f {print $1}' "$HERE/checksums.sha256")"
echo "SHA-256 $actual  $NAME.zip"
if [ -z "$expected" ]; then
  echo "error: no pinned checksum for $NAME.zip in packaging/checksums.sha256." >&2
  echo "Check the file against the publisher's checksum, then add this line:" >&2
  echo "$actual  $NAME.zip" >&2
  exit 1
fi
if [ "$actual" != "$expected" ]; then
  echo "error: checksum mismatch for $NAME.zip (expected $expected)" >&2
  exit 1
fi

(cd "$TMP" && 7z x -y "$NAME.zip" > /dev/null)
mkdir -p "$OUT/licenses/ffmpeg"
cp "$TMP/$NAME/bin/ffmpeg.exe" "$TMP/$NAME/bin/ffprobe.exe" "$OUT/"
cp "$TMP/$NAME/LICENSE" "$OUT/licenses/ffmpeg/LICENSE.txt"
[ -f "$TMP/$NAME/README.txt" ] && cp "$TMP/$NAME/README.txt" "$OUT/licenses/ffmpeg/README.txt"
cat > "$OUT/licenses/ffmpeg/NOTICE.txt" <<NOTICE
Framehand runs FFmpeg ${VERSION} (gyan.dev "essentials" build) as a separate
program for reading and writing media. Framehand doesn't link it.

This FFmpeg build includes x264 and x265 and is licensed under the GNU
General Public License version 3 (LICENSE.txt in this folder).

FFmpeg source code: https://ffmpeg.org/download.html
This build and the source of the libraries in it: https://www.gyan.dev/ffmpeg/builds/
Release used: ${URL}
SHA-256: ${actual}
NOTICE
echo "FFmpeg ${VERSION} ready in $OUT"
