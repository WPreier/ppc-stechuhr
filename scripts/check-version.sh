#!/bin/sh
# Copyright 2026 Ing. Wolfgang Preier
# SPDX-License-Identifier: Apache-2.0
#
# Prüft: VERSION ist SemVer, CHANGELOG enthält den Abschnitt, Markdown-Dateien
# tragen einen Lizenzhinweis, relative Links zeigen auf existierende Dateien
# und jede deutsche Dokumentation hat eine verlinkte englische Fassung.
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
for f in README.md README.en.md; do
  grep -Fq "[\`$V\`](VERSION)" "$f" || { echo "$f nennt nicht Version $V" >&2; fail=1; }
done
grep -Fq "const VERSION = \"$V\";" web/sw.js || { echo "web/sw.js nennt nicht Version $V" >&2; fail=1; }

# Jede deutsche Fassung hat eine englische und umgekehrt; beide verlinken aufeinander.
pair() {
  # $1 deutsche Datei, $2 englische Datei, $3 Link de→en, $4 Link en→de
  [ -f "$1" ] && [ -f "$2" ] || { echo "Sprachfassung fehlt: $1 / $2" >&2; fail=1; return; }
  grep -Fq "[English]($3)" "$1" || { echo "Link auf $2 fehlt in $1" >&2; fail=1; }
  grep -Fq "[Deutsch]($4)" "$2" || { echo "Link auf $1 fehlt in $2" >&2; fail=1; }
}
pair README.md README.en.md README.en.md README.md
pair SECURITY.md SECURITY.en.md SECURITY.en.md SECURITY.md
for n in $(git ls-files 'docs/*.md' | sed -e 's#^docs/en/#docs/#' -e 's#^docs/##' | sort -u); do
  case "$n" in
    SECURITY_REMEDIATION_*) ;; # Berichte je Version, nur Deutsch
    adr/*) pair "docs/$n" "docs/en/$n" "../en/$n" "../../$n" ;;
    *) pair "docs/$n" "docs/en/$n" "en/$n" "../$n" ;;
  esac
done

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
