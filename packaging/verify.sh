# Shared by the fetch scripts: check a download against checksums.sha256.
# verify <file> <name>: fails (after printing the line to pin) when the name
# isn't pinned or the hash differs.
verify() {
  local file="$1" name="$2" actual expected
  actual="$(sha256sum "$file" | cut -d' ' -f1)"
  expected="$(awk -v f="$name" '$2 == f {print $1}' "$(dirname "${BASH_SOURCE[0]}")/checksums.sha256")"
  echo "SHA-256 $actual  $name"
  if [ -z "$expected" ]; then
    echo "error: no pinned checksum for $name; after checking it, add: $actual  $name" >&2
    MISSING=1
    return 0
  fi
  if [ "$actual" != "$expected" ]; then
    echo "error: checksum mismatch for $name (expected $expected)" >&2
    exit 1
  fi
}
