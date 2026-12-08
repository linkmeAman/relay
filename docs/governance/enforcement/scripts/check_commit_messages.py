#!/usr/bin/env python3
"""Check commit subjects or PR titles for Conventional Commits and rule/ADR ID citations.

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


def validate_subject(label: str, subject: str) -> list[str]:
    """Validate a single commit subject or PR title against WF-005 and WF-006."""
    text = subject.strip()
    errors: list[str] = []
    if len(text) >= 2 and text.startswith('`') and text.endswith('`'):
        errors.append(
            f'{label}:1: subject {text!r} is wrapped in backticks; '
            'remove the surrounding backticks (WF-005)'
        )
    elif not CONVENTIONAL_RE.match(text):
        errors.append(
            f'{label}:1: commit subject `{text}` must match Conventional Commits '
            '`type(scope): summary` (WF-005)'
        )
    if not RULE_OR_ADR_IN_PARENS_RE.search(text):
        errors.append(
            f'{label}:1: commit subject `{text}` must cite at least one rule/ADR ID in parentheses '
            '(AGENTS rule 3, WF-006)'
        )
    return errors


def check_subject(subject: str) -> list[str]:
    """Validate one subject string (such as a squash-merge PR title)."""
    return validate_subject('subject', subject)


def check(root: Path, rev_range: str) -> tuple[list[str], int]:
    """Validate non-merge commit subjects in rev_range."""
    commits, err = read_commits(root, rev_range)
    if err is not None:
        return [f'git:1: failed to inspect commit range `{rev_range}`: {err}'], 0

    errors: list[str] = []
    for sha, subject in commits:
        errors.extend(validate_subject(sha, subject))
    return errors, len(commits)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('rev_range', nargs='?', help='git commit range (e.g. origin/main..HEAD)')
    parser.add_argument('--subject', help='single commit or PR title subject string to check')
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')

    raw_argv = list(sys.argv[1:] if argv is None else argv)
    normalized: list[str] = []
    i = 0
    while i < len(raw_argv):
        if raw_argv[i] == '--subject' and i + 1 < len(raw_argv):
            normalized.append(f'--subject={raw_argv[i + 1]}')
            i += 2
        else:
            normalized.append(raw_argv[i])
            i += 1
    args = parser.parse_args(normalized)

    if args.subject is not None and args.rev_range is not None:
        parser.error('cannot pass both rev_range and --subject')
    if args.subject is None and args.rev_range is None:
        parser.error('either rev_range or --subject is required')

    if args.subject is not None:
        errors = check_subject(args.subject)
        if errors:
            print('\n'.join(errors))
            return 1
        print('commit subject OK: 1 subject checked')
        return 0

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
