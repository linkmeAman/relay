#!/usr/bin/env python3
"""Check non-merge commit subjects for Conventional Commits and rule/ADR ID citations.

Rules: AGENTS.md hard rule 3; WF-005, WF-006.
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

CONVENTIONAL_RE = re.compile(
    r'^(?:feat|fix|chore|docs|refactor|test|ci)\([a-z0-9][a-z0-9_.,/-]*\)!?:\s+\S.*$'
)
RULE_OR_ADR_IN_PARENS_RE = re.compile(
    r'\([^)]*\b(?:ADR-\d{3}|(?:DEC|ARC|SOL|BE|PRO|CE|UIA|UID|SEC|TST|OPS|REL|WF)-\d{3})\b[^)]*\)'
)


def read_commits(root: Path, rev_range: str) -> tuple[list[tuple[str, str]], str | None]:
    """Return (sha, subject) pairs for non-merge commits in rev_range, or an error."""
    res = subprocess.run(
        ['git', '-C', str(root), 'log', '--no-merges', '--format=%h%x00%s', rev_range],
        capture_output=True,
        text=True,
    )
    if res.returncode != 0:
        msg = ((res.stderr or res.stdout).strip().splitlines() or [f'git log exited {res.returncode}'])[0]
        return [], msg
    commits: list[tuple[str, str]] = []
    for line in res.stdout.splitlines():
        if not line.strip():
            continue
        sha, _, subject = line.partition('\x00')
        commits.append((sha.strip(), subject.strip()))
    return commits, None


def check(root: Path, rev_range: str) -> tuple[list[str], int]:
    """Validate non-merge commit subjects in rev_range."""
    commits, err = read_commits(root, rev_range)
    if err is not None:
        return [f'git:1: failed to inspect commit range `{rev_range}`: {err}'], 0

    errors: list[str] = []
    for sha, subject in commits:
        if not CONVENTIONAL_RE.match(subject):
            errors.append(
                f'{sha}:1: commit subject `{subject}` must match Conventional Commits '
                '`type(scope): summary` (WF-005)'
            )
        if not RULE_OR_ADR_IN_PARENS_RE.search(subject):
            errors.append(
                f'{sha}:1: commit subject `{subject}` must cite at least one rule/ADR ID in parentheses '
                '(AGENTS rule 3, WF-006)'
            )
    return errors, len(commits)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('rev_range', help='git commit range (e.g. origin/main..HEAD)')
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')
    args = parser.parse_args()

    root = args.root.resolve()
    if not root.is_dir():
        print(f'{args.root}:1: not a directory')
        return 1

    errors, count = check(root, args.rev_range)
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'commit messages OK: {count} non-merge commits checked in {args.rev_range}')
    return 0


if __name__ == '__main__':
    sys.exit(main())
