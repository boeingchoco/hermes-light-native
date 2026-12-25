#!/usr/bin/env bash
# Prints the section of one version from CHANGELOG.md: release-notes.sh 1.2.3
# Fails when Cargo.toml has another version or the changelog has no such section.
set -euo pipefail
version=${1:?usage: release-notes.sh VERSION}
cd "$(dirname "$0")/.."
in_cargo=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
[ "$in_cargo" = "$version" ] || { echo "Cargo.toml has version $in_cargo, not $version" >&2; exit 1; }
notes=$(awk -v head="## [$version]" 'index($0, head) == 1 { on = 1; next } on && (/^## / || /^\[[^]]*\]: /) { exit } on' CHANGELOG.md)
[ -n "${notes//[[:space:]]/}" ] || { echo "CHANGELOG.md has no section [$version]" >&2; exit 1; }
# A release page breaks the line where the text does, so wrapped lines become one again.
awk '
  /^[[:space:]]*$/ || /^(#|- )/ { if (line != "") print line; line = $0; if (line == "") print ""; next }
  { sub(/^ +/, ""); line = line == "" ? $0 : line " " $0 }
  END { if (line != "") print line }' <<<"$notes"
