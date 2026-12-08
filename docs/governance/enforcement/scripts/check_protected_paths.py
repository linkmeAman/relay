#!/usr/bin/env python3
"""Check git diff against a base ref for protected source docs and generated bridge files.

Rules: AGENTS.md hard rule 4; WF-031, WF-033, WF-026, DEC-009, DEC-013, CE-017, ARC-038.
"""
import argparse
import subprocess
import sys
from pathlib import Path

PRJ_DOCS_PREFIX = 'prj-docs/'
GENERATED_BRIDGE_PREFIX = 'apps/mobile/lib/bridge/generated/'
GENERATED_BRIDGE_RUST = 'crates/relay-bridge/src/frb_generated.rs'
BRIDGE_API_PREFIX = 'crates/relay-bridge/src/api/'
BRIDGE_API_FILE = 'crates/relay-bridge/src/api.rs'


def changed_files(root: Path, base_ref: str) -> tuple[list[str], str | None]:
    """Return repo-relative paths changed in `<base_ref>...HEAD`, or an error note."""
    res = subprocess.run(
        ['git', '-C', str(root), '-c', 'diff.quotepath=false', 'diff', '--name-only', f'{base_ref}...HEAD'],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        msg = ((res.stderr or res.stdout).strip().splitlines() or [f'git diff exited {res.returncode}'])[0]
        return [], msg
    paths = sorted(line.strip() for line in res.stdout.splitlines() if line.strip())
    return paths, None


def check(root: Path, base_ref: str) -> tuple[list[str], int]:
    """Validate changed paths vs base_ref for protected-path violations."""
    paths, err = changed_files(root, base_ref)
    if err is not None:
        return [f'git:1: diff against `{base_ref}` failed: {err}'], 0

    api_changed = any(
        p.startswith(BRIDGE_API_PREFIX) or p == BRIDGE_API_FILE
        for p in paths
    )
    errors: list[str] = []
    for rel in paths:
        if rel.startswith(PRJ_DOCS_PREFIX):
            errors.append(
                f'{rel}:1: protected source docs modified vs `{base_ref}` (WF-031, WF-033, DEC-009, DEC-013)'
            )
        elif (rel.startswith(GENERATED_BRIDGE_PREFIX) or rel == GENERATED_BRIDGE_RUST) and not api_changed:
            errors.append(
                f'{rel}:1: generated bridge file changed without `crates/relay-bridge/src/api/` change '
                f'vs `{base_ref}` (WF-026, WF-033, CE-017, ARC-038)'
            )
    return errors, len(paths)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('base_ref', help='git base ref to diff against (e.g. origin/main)')
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')
    args = parser.parse_args()

    root = args.root.resolve()
    if not root.is_dir():
        print(f'{args.root}:1: not a directory')
        return 1

    errors, count = check(root, args.base_ref)
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'protected paths OK: {count} changed files checked vs {args.base_ref}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
