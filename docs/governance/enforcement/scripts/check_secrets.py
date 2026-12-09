#!/usr/bin/env python3
"""Scan git-tracked files for committed secrets and env files.

Skips ``prj-docs/``, generated bridge files, lockfiles, binaries, and checker
self/fixtures. Under ``docs/protocol/fixtures/``, skips only the heuristic
``config-secret`` check while keeping all high-confidence secret patterns
(private-key, paseto, aws-access-key, github-token, slack-token) and
committed-env-file checks active.

Rules: SEC-032.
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
PROTOCOL_FIXTURES_PREFIX = 'docs/protocol/fixtures/'
CHECKER_SELF_PATHS = frozenset({
    'docs/governance/enforcement/scripts/check_secrets.py',
    'docs/governance/enforcement/scripts/test_check_secrets.py',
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
CONFIG_SUFFIXES = frozenset({'.toml', '.yaml', '.yml', '.json', '.env'})

ALLOW_COMMENT_RE = re.compile(r'secret-scan:\s*allow\s*\(\s*\S[^)]*\)')
SECRET_PATTERNS: tuple[tuple[str, re.Pattern[str]], ...] = (
    ('private-key', re.compile(r'-----BEGIN (?:[A-Za-z0-9_-]+\s+)*PRIVATE KEY(?:\s+BLOCK)?-----')),
    ('paseto', re.compile(r'(?<![A-Za-z0-9_.-])(?:k4\.(?:local|secret)|v4\.(?:local|public))\.[A-Za-z0-9_-]{32,}')),
    ('aws-access-key', re.compile(r'\bAKIA[0-9A-Z]{16}\b')),
    ('github-token', re.compile(r'\bgh[pousr]_[A-Za-z0-9]{36,}\b')),
    ('slack-token', re.compile(r'\bxox[abprs]-[A-Za-z0-9-]+\b')),
)
CONFIG_SECRET_RE = re.compile(
    r'''(?:^|[\s,{])(?:export\s+)?(["']?)[A-Za-z0-9_.-]*(?:password|secret|token|api_key)[A-Za-z0-9_.-]*\1\s*[:=]\s*(?:"((?:\\.|[^"\\\n]){12,})"|'((?:\\.|[^'\\\n]){12,})')''',
    re.IGNORECASE,
)
PLACEHOLDER_RE = re.compile(
    r'changeme|example|dev[-_]only|test|dummy|xxx|\$\{[^}]*\}',
    re.IGNORECASE,
)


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
    """Return True if rel is excluded from secret scanning."""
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


def is_committed_env_file(rel: str) -> bool:
    """Return True if rel is a tracked .env or .env.* file other than .env.example."""
    name = PurePosixPath(rel).name
    return name == '.env' or (name.startswith('.env.') and name != '.env.example')


def is_config_file(rel: str) -> bool:
    """Return True if rel is a TOML, YAML, JSON, or .env-like configuration file."""
    pure = PurePosixPath(rel)
    name = pure.name.lower()
    suffix = pure.suffix.lower()
    return suffix in CONFIG_SUFFIXES or name == '.env' or name.startswith('.env.')


def is_protocol_fixture(rel: str) -> bool:
    """Return True if rel is under docs/protocol/fixtures/."""
    return rel.startswith(PROTOCOL_FIXTURES_PREFIX)


def scan_text(rel: str, text: str) -> list[str]:
    """Scan a single decoded text file for secret patterns without emitting matched values."""
    errors: list[str] = []
    check_config_secret = is_config_file(rel) and not is_protocol_fixture(rel)

    for lineno, line in enumerate(text.splitlines(), 1):
        if ALLOW_COMMENT_RE.search(line):
            continue

        matched_specific = False
        for kind, pattern in SECRET_PATTERNS:
            if pattern.search(line):
                errors.append(f'{rel}:{lineno}: possible secret ({kind}) (SEC-032)')
                matched_specific = True

        if not matched_specific and check_config_secret:
            for m in CONFIG_SECRET_RE.finditer(line):
                value = m.group(2) if m.group(2) is not None else m.group(3)
                if not PLACEHOLDER_RE.search(value):
                    errors.append(f'{rel}:{lineno}: possible secret (config-secret) (SEC-032)')
                    break

    return errors


def check(root: Path) -> tuple[list[str], int]:
    """Scan git-tracked files under root for potential committed secrets."""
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

        if is_committed_env_file(rel):
            scanned += 1
            errors.append(f'{rel}:1: possible secret (committed-env-file) (SEC-032)')
            continue

        raw = fpath.read_bytes()
        if b'\x00' in raw:
            continue
        try:
            text = raw.decode('utf-8')
        except UnicodeDecodeError:
            continue

        scanned += 1
        errors.extend(scan_text(rel, text))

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
    print(f'secret scan OK: {scanned} files scanned')
    return 0


if __name__ == '__main__':
    sys.exit(main())
