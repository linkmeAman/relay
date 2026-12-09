#!/usr/bin/env python3
"""Check git-tracked files for untracked TODO/FIXME references.

Rules: WF-029.
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path, PurePosixPath

PRJ_DOCS_PREFIX = 'prj-docs/'
GENERATED_BRIDGE_PREFIX = 'apps/mobile/lib/bridge/generated/'
GENERATED_BRIDGE_RUST = 'crates/relay-bridge/src/frb_generated.rs'
CHECKER_FIXTURES_PREFIX = 'docs/governance/enforcement/scripts/fixtures/'
CHECKER_SELF_PATHS = frozenset({
    'docs/governance/enforcement/scripts/check_todos.py',
    'docs/governance/enforcement/scripts/test_check_todos.py',
})
LOCKFILE_NAMES = frozenset({
    'package-lock.json',
    'pnpm-lock.yaml',
    'npm-shrinkwrap.json',
    'yarn.lock',
    'composer.lock',
    'flake.lock',
})
BINARY_EXTENSIONS = frozenset({
    '.7z', '.a', '.aab', '.apk', '.bin', '.bmp', '.bz2', '.class', '.db', '.dll',
    '.dylib', '.eot', '.exe', '.gif', '.gz', '.ico', '.ipa', '.jar', '.jpeg',
    '.jpg', '.mp3', '.mp4', '.o', '.obj', '.ogg', '.otf', '.pdf', '.png',
    '.pyc', '.pyo', '.so', '.sqlite', '.sqlite3', '.svgz', '.tar', '.tiff',
    '.ttf', '.wasm', '.wav', '.webm', '.webp', '.woff', '.woff2', '.xcuserstate',
    '.xz', '.zip',
})

UNTRACKED_TODO_RE = re.compile(r'\b(TODO|FIXME)\b(?!\((?:#\d+|ADR-\d+)\))')
GOV_MARKER_RE = re.compile(r'\b(TODO|FIXME)\b(?!\((?:#\d+|ADR-\d+)\))\s*:')
INLINE_CODE_RE = re.compile(r'`+[^`]*`+')
FENCE_RE = re.compile(r'^\s{0,3}(`{3,}|~{3,})')


def git_tracked_files(root: Path) -> tuple[list[str], str | None]:
    """Return sorted repo-relative paths of git-tracked files under root."""
    res = subprocess.run(
        ['git', '-C', str(root), '-c', 'core.quotepath=false', 'ls-files', '-z'],
        capture_output=True,
    )
    if res.returncode != 0:
        err = (res.stderr or res.stdout).decode('utf-8', errors='replace').strip()
        first_line = (err.splitlines() or [f'git ls-files exited {res.returncode}'])[0]
        return [], first_line
    paths = [
        entry.decode('utf-8', errors='surrogateescape').replace('\\', '/')
        for entry in res.stdout.split(b'\x00')
        if entry
    ]
    return sorted(paths), None


def should_skip_path(rel: str) -> bool:
    """Return True if rel is excluded from TODO/FIXME scanning."""
    if (
        rel.startswith(PRJ_DOCS_PREFIX)
        or rel.startswith(GENERATED_BRIDGE_PREFIX)
        or rel == GENERATED_BRIDGE_RUST
        or rel.startswith(CHECKER_FIXTURES_PREFIX)
        or rel in CHECKER_SELF_PATHS
    ):
        return True
    pure = PurePosixPath(rel)
    if pure.name.endswith('.lock') or pure.name in LOCKFILE_NAMES:
        return True
    if pure.suffix.lower() in BINARY_EXTENSIONS:
        return True
    return False


def is_governance_markdown(rel: str) -> bool:
    """Return True if rel is a markdown file under docs/governance/."""
    return rel.startswith('docs/governance/') and rel.endswith('.md')


def _scan_governance_markdown(rel: str, text: str) -> list[str]:
    """Flag untracked TODO/FIXME comments or markers in governance markdown, skipping rule text."""
    errors: list[str] = []
    fence: str | None = None
    in_html_comment = False

    for lineno, line in enumerate(text.splitlines(), 1):
        if not in_html_comment:
            fence_m = FENCE_RE.match(line)
            if fence_m:
                token = fence_m.group(1)
                if fence is None:
                    fence = token
                elif token[0] == fence[0] and len(token) >= len(fence):
                    fence = None
                continue
        if fence is not None:
            continue

        flagged = False
        pos = 0
        n = len(line)
        while pos < n:
            if in_html_comment:
                end = line.find('-->', pos)
                segment = line[pos:] if end == -1 else line[pos:end]
                if UNTRACKED_TODO_RE.search(segment):
                    flagged = True
                if end == -1:
                    pos = n
                else:
                    in_html_comment = False
                    pos = end + 3
            else:
                start = line.find('<!--', pos)
                segment = line[pos:] if start == -1 else line[pos:start]
                stripped = INLINE_CODE_RE.sub(' ', segment)
                if GOV_MARKER_RE.search(stripped):
                    flagged = True
                if start == -1:
                    pos = n
                else:
                    in_html_comment = True
                    pos = start + 4

        if flagged:
            errors.append(f'{rel}:{lineno}: untracked TODO/FIXME (WF-029)')
    return errors


def _scan_text(rel: str, text: str) -> list[str]:
    """Scan a plain text source or config file for untracked TODO/FIXME."""
    errors: list[str] = []
    for lineno, line in enumerate(text.splitlines(), 1):
        if UNTRACKED_TODO_RE.search(line):
            errors.append(f'{rel}:{lineno}: untracked TODO/FIXME (WF-029)')
    return errors


def check(root: Path) -> tuple[list[str], int]:
    """Scan git-tracked files under root for untracked TODO/FIXME references."""
    paths, err = git_tracked_files(root)
    if err is not None:
        return [f'git:1: failed to list tracked files: {err}'], 0

    errors: list[str] = []
    scanned = 0
    for rel in paths:
        if should_skip_path(rel):
            continue
        fpath = root / rel
        if not fpath.is_file():
            continue
        raw = fpath.read_bytes()
        if b'\x00' in raw:
            continue
        try:
            text = raw.decode('utf-8')
        except UnicodeDecodeError:
            continue

        scanned += 1
        if is_governance_markdown(rel):
            errors.extend(_scan_governance_markdown(rel, text))
        else:
            errors.extend(_scan_text(rel, text))

    return errors, scanned


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')
    args = parser.parse_args()

    root = args.root.resolve()
    if not root.is_dir():
        print(f'{args.root}:1: not a directory')
        return 1

    errors, scanned = check(root)
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'todo check OK: {scanned} files scanned')
    return 0


if __name__ == '__main__':
    sys.exit(main())
