#!/bin/sh
# Copyright 2026 Ing. Wolfgang Preier
# SPDX-License-Identifier: Apache-2.0
#
# Raises VERSION (also in README, Cargo.toml and web/sw.js) and creates a new section in the CHANGELOG.
# Usage: scripts/bump-version.sh patch|minor|major
set -eu
cd "$(dirname "$0")/.."
KIND=${1:?patch, minor or major}
PREV=$(tr -d '[:space:]' < VERSION)
case "$PREV" in
  *[!0-9.]*|*..*|.*|*.) echo "invalid VERSION: $PREV" >&2; exit 1 ;;
esac
major=$(printf '%s' "$PREV" | cut -d. -f1)
minor=$(printf '%s' "$PREV" | cut -d. -f2)
patch=$(printf '%s' "$PREV" | cut -d. -f3)
case "$KIND" in
  major) major=$((major + 1)); minor=0; patch=0 ;;
  minor) minor=$((minor + 1)); patch=0 ;;
  patch) patch=$((patch + 1)) ;;
  *) echo "unknown: $KIND" >&2; exit 1 ;;
esac
NEXT="$major.$minor.$patch"
DATE=$(date -u +%Y-%m-%d)
grep -q '^## \[Unreleased\]' CHANGELOG.md || { echo "CHANGELOG.md without [Unreleased]" >&2; exit 1; }
TMP=$(mktemp)
trap 'rm -f "$TMP"' EXIT
awk -v ver="$NEXT" -v date="$DATE" '
  /^## \[Unreleased\]/ && !done { print; print ""; print "## [" ver "] - " date; done=1; next }
  { print }
' CHANGELOG.md > "$TMP"
cat "$TMP" > CHANGELOG.md
printf '%s\n' "$NEXT" > VERSION
sed "s/\[\`[0-9.]*\`\](VERSION)/[\`$NEXT\`](VERSION)/" README.md > "$TMP" && cat "$TMP" > README.md
sed "s/^const VERSION = \"[0-9.]*\";/const VERSION = \"$NEXT\";/" web/sw.js > "$TMP" && cat "$TMP" > web/sw.js
if [ -f Cargo.toml ]; then
  awk -v ver="$NEXT" '
    /^\[workspace\.package\]/ { inpkg=1 }
    /^\[/ && !/^\[workspace\.package\]/ { inpkg=0 }
    inpkg && /^version = / && !done { print "version = \"" ver "\""; done=1; next }
    { print }
  ' Cargo.toml > "$TMP" && cat "$TMP" > Cargo.toml
  if [ -f Cargo.lock ] && command -v cargo >/dev/null 2>&1; then
    cargo update --workspace --offline >/dev/null 2>&1 || cargo update --workspace >/dev/null
  fi
fi
echo "$PREV -> $NEXT"
