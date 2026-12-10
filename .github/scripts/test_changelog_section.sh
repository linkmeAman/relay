#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/changelog_section.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
cat > CHANGELOG.md <<'EOF'
# Changelog
## [Unreleased]
## [1.2.30] - Unreleased
Wrong section
## [1.2.3] - Unreleased
### Added
- A change
## [1.2.2]
### Added

EOF
[[ $(bash "$script" 1.2.3) == $'### Added\n- A change' ]]
for version in 1.2 1.2.2 missing ''; do
  if bash "$script" "$version" > /dev/null 2>&1; then
    echo "FAIL: expected rejection: $version"; exit 1
  fi
done
if bash "$script" > /dev/null 2>&1; then
  echo 'FAIL: expected missing argument rejection'; exit 1
fi
echo 'Changelog section tests passed.'
