#!/bin/sh
# Copyright 2026 Ing. Wolfgang Preier
# SPDX-License-Identifier: Apache-2.0
#
# Prüft: VERSION ist SemVer, CHANGELOG enthält den Abschnitt, Markdown-Dateien
# tragen einen Lizenzhinweis und relative Links zeigen auf existierende Dateien.
set -eu
cd "$(dirname "$0")/.."
fail=0
V=$(tr -d '[:space:]' < VERSION)
echo "$V" | grep -Eq '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$' \
  || { echo "VERSION ist kein SemVer: $V" >&2; fail=1; }
grep -Fq "## [$V]" CHANGELOG.md || { echo "CHANGELOG.md ohne Abschnitt [$V]" >&2; fail=1; }
if [ -f Cargo.toml ]; then
  CV=$(awk '/^\[workspace\.package\]/{p=1;next} /^\[/{p=0} p && /^version = /{gsub(/"/,"",$3); print $3; exit}' Cargo.toml)
  [ "$CV" = "$V" ] || { echo "Cargo.toml ($CV) weicht von VERSION ($V) ab" >&2; fail=1; }
fi
grep -Fq "[\`$V\`](VERSION)" README.md || { echo "README.md nennt nicht Version $V" >&2; fail=1; }

for f in $(git ls-files '*.md'); do
  case "$f" in README.md) continue ;; esac
  head -n 5 "$f" | grep -q 'Apache' || { echo "Lizenzhinweis fehlt: $f" >&2; fail=1; }
  dir=$(dirname "$f")
  # relative Links [text](pfad) ohne Schema und ohne reinen Anker
  for link in $(grep -oE '\]\([^)[:space:]]+\)' "$f" | sed -e 's/^](//' -e 's/)$//' -e 's/#.*$//' | sort -u); do
    case "$link" in ''|*:*) continue ;; esac
    [ -e "$dir/$link" ] || { echo "Toter Link in $f: $link" >&2; fail=1; }
  done
done
[ "$fail" -eq 0 ] && echo "ok: Version $V, Doku konsistent"
exit "$fail"
