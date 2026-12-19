#!/bin/sh
# Copyright 2026 Ing. Wolfgang Preier
# SPDX-License-Identifier: Apache-2.0
#
# Erhöht VERSION und legt im CHANGELOG einen neuen Abschnitt an.
# Usage: scripts/bump-version.sh patch|minor|major
set -eu
cd "$(dirname "$0")/.."
KIND=${1:?patch, minor oder major}
PREV=$(tr -d '[:space:]' < VERSION)
case "$PREV" in
  *[!0-9.]*|*..*|.*|*.) echo "ungültige VERSION: $PREV" >&2; exit 1 ;;
esac
major=$(printf '%s' "$PREV" | cut -d. -f1)
minor=$(printf '%s' "$PREV" | cut -d. -f2)
patch=$(printf '%s' "$PREV" | cut -d. -f3)
case "$KIND" in
  major) major=$((major + 1)); minor=0; patch=0 ;;
  minor) minor=$((minor + 1)); patch=0 ;;
  patch) patch=$((patch + 1)) ;;
  *) echo "unbekannt: $KIND" >&2; exit 1 ;;
esac
NEXT="$major.$minor.$patch"
DATE=$(date -u +%Y-%m-%d)
grep -q '^## \[Unreleased\]' CHANGELOG.md || { echo "CHANGELOG.md ohne [Unreleased]" >&2; exit 1; }
TMP=$(mktemp)
trap 'rm -f "$TMP"' EXIT
awk -v ver="$NEXT" -v date="$DATE" '
  /^## \[Unreleased\]/ && !done { print; print ""; print "## [" ver "] - " date; done=1; next }
  { print }
' CHANGELOG.md > "$TMP"
cat "$TMP" > CHANGELOG.md
printf '%s\n' "$NEXT" > VERSION
echo "$PREV -> $NEXT"
