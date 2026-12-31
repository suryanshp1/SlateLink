#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 || ! "$1" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "Usage: $0 <major.minor.patch>" >&2
  exit 1
fi

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
NEW_VERSION="$1"
PLIST="$ROOT/mac-shell/Info.plist"
CARGO="$ROOT/Cargo.toml"
CASK="$ROOT/packaging/slatelink.rb"

# Update workspace version in Cargo.toml
python3 - "$CARGO" "$NEW_VERSION" <<'PY'
import re, sys
path, ver = sys.argv[1], sys.argv[2]
text = open(path, "r", encoding="utf-8").read()
updated, count = re.subn(
    r'(?ms)(^\[workspace\.package\](?:(?!^\[).)*?^version\s*=\s*")[^"]+(")',
    rf'\g<1>{ver}\g<2>',
    text,
    count=1,
)
assert count == 1, "Failed to update [workspace.package].version"
open(path, "w", encoding="utf-8").write(updated)
PY

# Refresh Cargo.lock so --locked builds stay in sync
(cd "$ROOT" && cargo update --workspace --offline)

# Update CFBundleShortVersionString and bump CFBundleVersion integer
CURRENT_BUILD="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' "$PLIST")"
NEXT_BUILD="$((CURRENT_BUILD + 1))"
/usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $NEW_VERSION" "$PLIST"
/usr/libexec/PlistBuddy -c "Set :CFBundleVersion $NEXT_BUILD" "$PLIST"

# Update packaging/slatelink.rb version template
sed -i '' -E "s/^([[:space:]]*version \")[^\"]+(\")/\1${NEW_VERSION}\2/" "$CASK"
grep -qE "^[[:space:]]*version \"${NEW_VERSION}\"$" "$CASK" || {
  echo "error: failed to update version in $CASK" >&2
  exit 1
}

echo "Bumped SlateLink to v${NEW_VERSION} (build ${NEXT_BUILD})"
echo "Next: update CHANGELOG.md, commit, and run: git tag v${NEW_VERSION} && git push origin main v${NEW_VERSION}"
