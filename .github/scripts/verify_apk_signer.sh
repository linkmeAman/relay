#!/usr/bin/env bash
set -euo pipefail

expected=${1:-}
if [[ ! $expected =~ ^[0-9a-f]{64}$ ]]; then
  echo 'Invalid expected SHA-256 digest: expected 64 lowercase hexadecimal characters.' >&2
  exit 1
fi

digests=$(sed -nE 's/^(Signer #[0-9]+ certificate|V[0-9]+(\.[0-9]+)* Signer: certificate) SHA-256 digest: //p' | sort -u)
printf 'Signer digests found:\n%s\n' "$digests"
if [[ -z $digests ]]; then
  echo 'No signer digest found.' >&2
  exit 1
fi
if [[ $digests == *$'\n'* ]]; then
  echo 'More than one distinct signer digest found.' >&2
  exit 1
fi
if [[ $digests != "$expected" ]]; then
  echo 'Signer digest does not match the expected value.' >&2
  exit 1
fi
echo 'Signer digest matches.'
