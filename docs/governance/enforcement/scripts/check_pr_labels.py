#!/usr/bin/env python3
"""Check that a pull request carries the labels and notes its changed paths require.

Rules: WF-010 (`ci:pr-label-check`), PRO-005 (`ci:pr-label-compat`).

Inputs are the PR diff as ``git diff --name-status`` lines (statuses A, M, D,
T, U, Rnnn, Cnnn), the PR label names, and the PR body. CI passes labels and
body through environment variables (never shell-interpolated) and computes
the diff against the PR base.

Path table (prefixes ending in ``/`` match a directory tree; other entries
match one exact file). A path triggers a label when either side of a rename
matches.

| Label      | Rule    | Paths |
|------------|---------|-------|
| `compat`   | WF-010  | `crates/relay-protocol/` (wire contract crate, any change) |
| `compat`   | WF-010  | `docs/protocol/fixtures/` (golden fixtures, added/edited/removed/renamed) |
| `migration`| WF-010  | `server/relay-server/migrations/` (PostgreSQL), `crates/relay-storage/migrations/` (SQLite) |
| `security` | WF-010  | auth: `server/relay-server/src/modules/auth/`, `server/relay-server/src/infrastructure/postgres/auth.rs`, `server/relay-server/src/infrastructure/postgres/email_codes.rs`, `server/relay-server/src/transport/http/auth_routes.rs`, `server/relay-server/src/transport/http/bearer.rs`, `server/relay-server/src/transport/ws/authentication.rs`, `server/relay-server/src/transport/ws/connection.rs`, `crates/relay-core/src/account/`, `crates/relay-bridge/src/api/account.rs`, `apps/mobile/lib/features/auth/`, `apps/cli/src/session.rs` |
| `security` | WF-010  | crypto: `crates/relay-crypto/` |
| `security` | WF-010  | secrets handling: `server/relay-server/src/config/`, `server/relay-server/src/telemetry/redact.rs`, `apps/mobile/lib/services/secure_storage/`, `.env.example` |
| `security` | WF-010  | security configs: `deny.toml`, `docs/governance/enforcement/deny.toml`, `docs/governance/enforcement/scripts/check_secrets.py`, `.github/workflows/audit.yml` |
| `compat` + compatibility notes | PRO-005 | `docs/protocol/fixtures/` paths that existed on the base (status M, T, U, D, or the old side of R) |

Reading of the rules:
- WF-010 says "`crates/relay-protocol/` or `docs/protocol/` golden fixtures".
  `crates/relay-protocol/` holds no fixtures, so any change to that crate
  needs `compat`; under `docs/protocol/` only `fixtures/` holds golden
  fixtures, so prose such as `docs/protocol/README.md` does not. Adding a new
  fixture changes the golden set, so it needs `compat` under WF-010.
- PRO-005 applies only to edits or removals of existing fixtures. A rename
  removes the old path, so it counts. A pure addition (status A, or the new
  side of C) does not need compatibility notes.
- Labels match case-insensitively after trimming whitespace (`Compat` counts).

Compatibility notes convention (PRO-005), checked after HTML comments are
removed from the PR body:
- a line ``Compatibility: <text>`` (optionally a list item or bold), or
- a Markdown heading containing the word ``Compatibility`` followed by prose.
Empty text and bare placeholders (``n/a``, ``none``, ``tbd``, ``todo``, ``-``)
do not count. `.github/pull_request_template.md` carries the section.
"""
import argparse
import json
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

FIXTURES_PREFIX = 'docs/protocol/fixtures/'

# (label, rule ID, reason, path patterns). Keep in sync with the module docstring table.
LABEL_RULES: tuple[tuple[str, str, str, tuple[str, ...]], ...] = (
    ('compat', 'WF-010', 'protocol wire contract or golden fixture changed', (
        'crates/relay-protocol/',
        FIXTURES_PREFIX,
    )),
    ('migration', 'WF-010', 'PostgreSQL or SQLite migration added or changed', (
        'server/relay-server/migrations/',
        'crates/relay-storage/migrations/',
    )),
    ('security', 'WF-010', 'auth, relay-crypto, secrets handling, or security config changed', (
        # auth (server)
        'server/relay-server/src/modules/auth/',
        'server/relay-server/src/infrastructure/postgres/auth.rs',
        'server/relay-server/src/infrastructure/postgres/email_codes.rs',
        'server/relay-server/src/transport/http/auth_routes.rs',
        'server/relay-server/src/transport/http/bearer.rs',
        'server/relay-server/src/transport/ws/authentication.rs',
        'server/relay-server/src/transport/ws/connection.rs',
        # auth (clients)
        'crates/relay-core/src/account/',
        'crates/relay-bridge/src/api/account.rs',
        'apps/mobile/lib/features/auth/',
        'apps/cli/src/session.rs',
        # crypto
        'crates/relay-crypto/',
        # secrets handling
        'server/relay-server/src/config/',
        'server/relay-server/src/telemetry/redact.rs',
        'apps/mobile/lib/services/secure_storage/',
        '.env.example',
        # security configs
        'deny.toml',
        'docs/governance/enforcement/deny.toml',
        'docs/governance/enforcement/scripts/check_secrets.py',
        '.github/workflows/audit.yml',
    )),
)
RULE_IDS = ('WF-010', 'PRO-005')
# Statuses where the (old) path existed on the base and was edited or removed.
EXISTING_EDIT_STATUSES = frozenset('MTUD')
PLACEHOLDERS = frozenset({'', 'n/a', 'na', 'none', 'tbd', 'todo', '-'})
HTML_COMMENT_RE = re.compile(r'<!--.*?-->', re.DOTALL)
HEADING_RE = re.compile(r'^\s{0,3}#{1,6}\s+(.*?)\s*#*\s*$')
COMPAT_LINE_RE = re.compile(
    r'^\s*(?:[-*+]\s+)?(?:\*\*|__)?compatibility(?:\s+impact)?\s*(?:\*\*|__)?\s*:\s*(?:\*\*|__)?(.*)$',
    re.IGNORECASE,
)
LIST_MARKER_RE = re.compile(r'^\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s+)?')
THEMATIC_BREAK_RE = re.compile(r'^\s*(?:(?:-[ \t]*){3,}|(?:\*[ \t]*){3,}|(?:_[ \t]*){3,})\s*$')


@dataclass(frozen=True)
class Change:
    """One `git diff --name-status` entry."""

    status: str  # first letter: A, M, D, T, U, R, C
    path: str  # new path (or the only path)
    old_path: str | None = None  # source path for R/C


def _parse_nul_name_status(text: str) -> list[Change]:
    """Parse `git diff --name-status -z` NUL-delimited output into changes."""
    tokens = text.split('\x00')
    if tokens[-1] == '':
        tokens.pop()
    changes: list[Change] = []
    i = 0
    while i < len(tokens):
        raw_status = tokens[i]
        status = raw_status.strip()[:1].upper()
        if not status:
            raise ValueError(f'unparseable --name-status -z entry at token {i}: {raw_status!r}')
        if status in ('R', 'C'):
            if i + 2 >= len(tokens) or not tokens[i + 1] or not tokens[i + 2]:
                raise ValueError(f'truncated --name-status -z {raw_status!r} entry')
            changes.append(Change(status, tokens[i + 2], tokens[i + 1]))
            i += 3
        else:
            if i + 1 >= len(tokens) or not tokens[i + 1]:
                raise ValueError(f'truncated --name-status -z {raw_status!r} entry')
            changes.append(Change(status, tokens[i + 1]))
            i += 2
    return changes


def parse_name_status(text: str) -> list[Change]:
    """Parse `git diff --name-status` (or `--name-status -z`) output into changes."""
    if '\x00' in text:
        return _parse_nul_name_status(text)
    changes: list[Change] = []
    for raw in text.splitlines():
        if not raw.strip():
            continue
        parts = raw.split('\t')
        status = parts[0].strip()[:1].upper()
        if status in ('R', 'C') and len(parts) >= 3:
            changes.append(Change(status, parts[2].strip(), parts[1].strip()))
        elif len(parts) >= 2:
            changes.append(Change(status, parts[1].strip()))
        else:
            raise ValueError(f'unparseable --name-status line: {raw!r}')
    return changes


def normalize_labels(labels) -> set[str]:
    """Return labels lower-cased and trimmed for case-insensitive matching."""
    return {str(label).strip().lower() for label in labels if str(label).strip()}


def matches(path: str, patterns: tuple[str, ...]) -> bool:
    """Return True if path is under a directory pattern or equals a file pattern."""
    return any(path.startswith(p) if p.endswith('/') else path == p for p in patterns)


def touched_paths(change: Change) -> list[str]:
    """Paths a change affects: both sides of a rename, only the new side of a copy."""
    if change.status == 'R' and change.old_path:
        return [change.old_path, change.path]
    return [change.path]


def edited_existing_fixtures(changes: list[Change]) -> list[str]:
    """Return existing docs/protocol fixtures that were edited, removed, or renamed away."""
    found: list[str] = []
    for ch in changes:
        if ch.status in EXISTING_EDIT_STATUSES and ch.path.startswith(FIXTURES_PREFIX):
            found.append(ch.path)
        elif ch.status == 'R' and ch.old_path and ch.old_path.startswith(FIXTURES_PREFIX):
            found.append(ch.old_path)
    return sorted(set(found))


def _meaningful(text: str) -> bool:
    if THEMATIC_BREAK_RE.match(text):
        return False
    cleaned = text.strip().strip('*_`').strip()
    return cleaned.lower().rstrip('.') not in PLACEHOLDERS


def has_compat_notes(body: str) -> bool:
    """Return True if the PR body documents compatibility impact (see module docstring)."""
    lines = HTML_COMMENT_RE.sub('', body or '').splitlines()
    in_section = False
    for line in lines:
        m = COMPAT_LINE_RE.match(line)
        if m:
            if _meaningful(m.group(1)):
                return True
            continue
        heading = HEADING_RE.match(line)
        if heading:
            in_section = re.search(r'\bcompatibility\b', heading.group(1), re.IGNORECASE) is not None
            continue
        if in_section and not THEMATIC_BREAK_RE.match(line) and _meaningful(LIST_MARKER_RE.sub('', line)):
            return True
    return False


def check(changes: list[Change], labels, body: str, rules=RULE_IDS) -> list[str]:
    """Return `RULE-ID: message` violations for the given diff, labels, and body."""
    have = normalize_labels(labels)
    errors: list[str] = []
    if 'WF-010' in rules:
        for label, rule_id, reason, patterns in LABEL_RULES:
            hits = sorted({p for ch in changes for p in touched_paths(ch) if matches(p, patterns)})
            if hits and label not in have:
                shown = ', '.join(hits[:5]) + (f' (+{len(hits) - 5} more)' if len(hits) > 5 else '')
                errors.append(f'{rule_id}: missing `{label}` label: {reason}: {shown}')
    if 'PRO-005' in rules:
        fixtures = edited_existing_fixtures(changes)
        if fixtures:
            shown = ', '.join(fixtures)
            if 'compat' not in have:
                errors.append(f'PRO-005: missing `compat` label: existing protocol fixture edited or removed: {shown}')
            if not has_compat_notes(body):
                errors.append(
                    'PRO-005: PR body must document backward-compatibility impact for deployed clients '
                    f'(add a `Compatibility: <impact>` line or a `## Compatibility` section): {shown}'
                )
    return errors


def diff_name_status(root: Path, base_ref: str) -> str:
    """Return `git diff --name-status -z -M <base_ref>...HEAD` output."""
    res = subprocess.run(
        ['git', '-C', str(root), 'diff', '--name-status', '-z', '-M', f'{base_ref}...HEAD'],
        capture_output=True,
        text=True,
        encoding='utf-8',
    )
    if res.returncode != 0:
        msg = ((res.stderr or res.stdout).strip().splitlines() or [f'git diff exited {res.returncode}'])[0]
        raise RuntimeError(f'diff against `{base_ref}` failed: {msg}')
    return res.stdout


def _read_text(path: str) -> str:
    return sys.stdin.read() if path == '-' else Path(path).read_text(encoding='utf-8')


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    src = parser.add_mutually_exclusive_group(required=True)
    src.add_argument('--base-ref', help='git base ref; diffs `<base-ref>...HEAD` with --name-status -M')
    src.add_argument('--name-status-file', help='file with `git diff --name-status` output (`-` for stdin)')
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')
    parser.add_argument('--label', action='append', default=[], help='PR label (repeatable)')
    parser.add_argument('--labels-json', default=None,
                        help='JSON array of PR label names (default: $PR_LABELS)')
    parser.add_argument('--body-file', default=None, help='file with the PR body (default: $PR_BODY)')
    parser.add_argument('--rule', choices=RULE_IDS, action='append', default=None,
                        help='limit to one rule (repeatable; default: all)')
    args = parser.parse_args()

    labels = list(args.label)
    labels_json = args.labels_json if args.labels_json is not None else os.environ.get('PR_LABELS', '')
    if labels_json.strip():
        try:
            parsed = json.loads(labels_json)
        except json.JSONDecodeError as exc:
            print(f'labels:1: invalid labels JSON: {exc}')
            return 1
        if not isinstance(parsed, list):
            print('labels:1: labels JSON must be an array of names')
            return 1
        labels.extend(parsed)
    body = _read_text(args.body_file) if args.body_file else os.environ.get('PR_BODY', '')

    try:
        text = (_read_text(args.name_status_file) if args.name_status_file
                else diff_name_status(args.root.resolve(), args.base_ref))
        changes = parse_name_status(text)
    except (OSError, RuntimeError, ValueError) as exc:
        print(f'git:1: {exc}')
        return 1

    rules = tuple(args.rule) if args.rule else RULE_IDS
    errors = check(changes, labels, body, rules)
    if errors:
        print('\n'.join(errors))
        return 1
    shown = ', '.join(sorted(normalize_labels(labels))) or 'none'
    print(f"PR labels OK ({', '.join(rules)}): {len(changes)} changed paths checked; labels: {shown}")
    return 0


if __name__ == '__main__':
    sys.exit(main())
