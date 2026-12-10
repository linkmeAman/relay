#!/usr/bin/env bash
set -euo pipefail

script="$(dirname "$0")/verify_apk_signer.sh"
expected=c79ca5a259ba24e89dc02af4d3b7d032e55b2d785cf499d81f69ebf2e058a777
other=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
v2="V2 Signer: certificate DN: CN=Relay Upload
V2 Signer: certificate SHA-256 digest: $expected
V2 Signer: certificate SHA-1 digest: ignored"

check() {
  local result=$1 input=$2 value=$3
  if printf '%s\n' "$input" | bash "$script" "$value" > /dev/null 2>&1; then
    [[ $result == pass ]] || { echo "FAIL: expected rejection: $input"; exit 1; }
  else
    [[ $result == fail ]] || { echo "FAIL: expected acceptance: $input"; exit 1; }
  fi
}

check pass "$v2" "$expected"
check pass "$v2
V3 Signer: certificate SHA-256 digest: $expected" "$expected"
check pass "Signer #1 certificate SHA-256 digest: $expected" "$expected"
check pass "V3.1 Signer: certificate SHA-256 digest: $expected
V4 Signer: certificate SHA-256 digest: $expected" "$expected"
check fail "$v2" "$other"
check fail "$v2
Signer #2 certificate SHA-256 digest: $other" "$expected"
check fail 'No certificates' "$expected"
check fail "$v2" "$(printf '%s' "$expected" | tr '[:lower:]' '[:upper:]')"
check fail "$v2" invalid
check fail "$v2" ''
echo 'APK signer verification tests passed.'
