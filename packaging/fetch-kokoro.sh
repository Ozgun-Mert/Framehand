#!/usr/bin/env bash
# Fetch what Framehand's Kokoro voice needs for the Windows build, each from
# its own publisher, pinned and checked against checksums.sha256:
#   - the Kokoro-82M model and voices (Apache-2.0), ONNX export published by
#     onnx-community on Hugging Face (cross-checked with Hugging Face's own
#     SHA-256 for the file),
#   - ONNX Runtime (MIT) from Microsoft's GitHub releases,
#   - espeak-ng (GPL-3.0, a separate program, RULES 19) from its GitHub
#     releases.
# Usage: fetch-kokoro.sh <out-dir>   (makes <out-dir>/kokoro/ and licenses)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=verify.sh
. "$HERE/verify.sh"
OUT="${1:?usage: fetch-kokoro.sh <out-dir>}"
TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT
MISSING=0

HF="https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX/resolve/main"
ORT_VERSION="1.22.0"
ESPEAK_VERSION="1.52.0"
VOICES="af_heart af_bella af_nicole am_michael am_fenrir bf_emma bm_george ef_dora em_alex ff_siwis if_sara pf_dora hf_alpha"

K="$OUT/kokoro"
mkdir -p "$K/voices" "$OUT/licenses/kokoro" "$OUT/licenses/onnxruntime" "$OUT/licenses/espeak-ng"

hf() { # hf <path in repo> <dest> <pinned name>
  curl -fsSL --retry 3 -o "$2" "$HF/$1"
  # Hugging Face names a large (LFS) file by its SHA-256 and a small one by
  # its git blob SHA-1, in the linked ETag.
  local etag actual
  etag="$(curl -fsSI "$HF/$1" | tr -d '\r' | awk -F'"' 'tolower($0) ~ /^x-linked-etag:/ {print $2}')"
  if [ ${#etag} = 40 ]; then
    actual="$({ printf 'blob %s\0' "$(wc -c < "$2" | tr -d ' ')"; cat "$2"; } | sha1sum | cut -d' ' -f1)"
  else
    actual="$(sha256sum "$2" | cut -d' ' -f1)"
  fi
  if [ -z "$etag" ]; then
    echo "error: Hugging Face gave no checksum for $1" >&2
    exit 1
  fi
  if [ "$etag" != "$actual" ]; then
    echo "error: $1 doesn't match Hugging Face's checksum ($etag)" >&2
    exit 1
  fi
  verify "$2" "$3"
}

echo "Kokoro model and voices"
hf onnx/model_quantized.onnx "$K/model.onnx" kokoro-model_quantized.onnx
hf tokenizer.json "$K/tokenizer.json" kokoro-tokenizer.json
for v in $VOICES; do
  hf "voices/$v.bin" "$K/voices/$v.bin" "kokoro-voice-$v.bin"
done

echo "ONNX Runtime $ORT_VERSION"
ORT="onnxruntime-win-x64-$ORT_VERSION"
curl -fsSL --retry 3 -o "$TMP/$ORT.zip" "https://github.com/microsoft/onnxruntime/releases/download/v$ORT_VERSION/$ORT.zip"
verify "$TMP/$ORT.zip" "$ORT.zip"
(cd "$TMP" && 7z x -y "$ORT.zip" > /dev/null)
cp "$TMP/$ORT/lib/onnxruntime.dll" "$K/"
[ -f "$TMP/$ORT/lib/onnxruntime_providers_shared.dll" ] && cp "$TMP/$ORT/lib/onnxruntime_providers_shared.dll" "$K/"
cp "$TMP/$ORT/LICENSE" "$OUT/licenses/onnxruntime/LICENSE.txt"
[ -f "$TMP/$ORT/ThirdPartyNotices.txt" ] && cp "$TMP/$ORT/ThirdPartyNotices.txt" "$OUT/licenses/onnxruntime/"

echo "espeak-ng $ESPEAK_VERSION"
curl -fsSL --retry 3 -o "$TMP/espeak-ng.msi" "https://github.com/espeak-ng/espeak-ng/releases/download/$ESPEAK_VERSION/espeak-ng.msi"
verify "$TMP/espeak-ng.msi" "espeak-ng-$ESPEAK_VERSION.msi"
mkdir -p "$TMP/espeak"
powershell -NoProfile -Command "Start-Process msiexec -Wait -ArgumentList '/a', '$(cygpath -w "$TMP/espeak-ng.msi")', '/qn', 'TARGETDIR=$(cygpath -w "$TMP/espeak")'"
exe="$(find "$TMP/espeak" -iname espeak-ng.exe | head -1)"
[ -n "$exe" ] || { echo "error: espeak-ng.exe not in the installer" >&2; exit 1; }
src="$(dirname "$exe")"
mkdir -p "$K/espeak-ng"
cp "$exe" "$K/espeak-ng/"
cp "$src"/*.dll "$K/espeak-ng/" 2>/dev/null || true
cp -r "$src/espeak-ng-data" "$K/espeak-ng/"
cat > "$OUT/licenses/espeak-ng/NOTICE.txt" <<NOTICE
Framehand's voice program runs espeak-ng ${ESPEAK_VERSION} as a separate
program to turn text into phonemes. Framehand doesn't link it.

espeak-ng is licensed under the GNU General Public License version 3 or later.
Source code: https://github.com/espeak-ng/espeak-ng/tree/${ESPEAK_VERSION}
License text: https://github.com/espeak-ng/espeak-ng/blob/${ESPEAK_VERSION}/COPYING
NOTICE
cat > "$OUT/licenses/kokoro/NOTICE.txt" <<NOTICE
Kokoro-82M by hexgrad, Apache License 2.0: https://huggingface.co/hexgrad/Kokoro-82M
ONNX export used: https://huggingface.co/onnx-community/Kokoro-82M-v1.0-ONNX
(model_quantized.onnx, tokenizer.json and the voices in kokoro/voices).
NOTICE

if [ "$MISSING" = 1 ]; then
  echo "error: pin the checksums above in packaging/checksums.sha256" >&2
  exit 1
fi
echo "Kokoro ready in $K"
