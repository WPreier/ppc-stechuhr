#!/bin/sh
# Copyright 2026 Ing. Wolfgang Preier
# SPDX-License-Identifier: Apache-2.0
#
# Checks: VERSION is SemVer, CHANGELOG contains the section, Markdown files carry a
# licence notice and relative links point to existing files.
set -eu
cd "$(dirname "$0")/.."
fail=0
V=$(tr -d '[:space:]' < VERSION)
echo "$V" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' \
  || { echo "VERSION is not SemVer: $V" >&2; fail=1; }
grep -Fq "## [$V]" CHANGELOG.md || { echo "CHANGELOG.md without section [$V]" >&2; fail=1; }
if [ -f Cargo.toml ]; then
  CV=$(awk '/^\[workspace\.package\]/{p=1;next} /^\[/{p=0} p && /^version = /{gsub(/"/,"",$3); print $3; exit}' Cargo.toml)
  [ "$CV" = "$V" ] || { echo "Cargo.toml ($CV) differs from VERSION ($V)" >&2; fail=1; }
fi
grep -Fq "[\`$V\`](VERSION)" README.md || { echo "README.md does not state version $V" >&2; fail=1; }
grep -Fq "const VERSION = \"$V\";" web/sw.js || { echo "web/sw.js does not state version $V" >&2; fail=1; }

for f in $(git ls-files '*.md'); do
  case "$f" in README.md) continue ;; esac
  head -n 5 "$f" | grep -q 'Apache' || { echo "Licence notice missing: $f" >&2; fail=1; }
  dir=$(dirname "$f")
  # relative links [text](path) without scheme and without pure anchors
  for link in $(grep -oE '\]\([^)[:space:]]+\)' "$f" | sed -e 's/^](//' -e 's/)$//' -e 's/#.*$//' | sort -u); do
    case "$link" in ''|*:*) continue ;; esac
    [ -e "$dir/$link" ] || { echo "Dead link in $f: $link" >&2; fail=1; }
  done
done
[ "$fail" -eq 0 ] && echo "ok: version $V, documentation consistent"
exit "$fail"
