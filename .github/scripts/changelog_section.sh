#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 || -z $1 ]]; then
  echo "Usage: $0 <version>" >&2
  exit 1
fi
awk -v version="$1" '
  /^## / {
    if (found) exit
    if (index($0, "## [" version "]") == 1 && (length($0) == length("## [" version "]") || substr($0, length("## [" version "]") + 1, 3) == " - ")) found=1
    next
  }
  found { body = body $0 "\n"; if ($0 !~ /^[[:space:]]*#/ && $0 ~ /[^[:space:]]/) content=1 }
  END { if (!found || !content) exit 1; printf "%s", body }
' CHANGELOG.md || { echo "Missing or empty changelog section: $1" >&2; exit 1; }
