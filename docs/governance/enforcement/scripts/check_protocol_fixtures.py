#!/usr/bin/env python3
"""Check protocol golden JSON fixtures are valid and referenced by crate tests.

Rules: PRO-004, TST-012.
"""
import argparse
import json
import re
import sys
from pathlib import Path

INCLUDE_STR_RE = re.compile(r'include_str!\s*\(\s*r?(#*)"([^"]*)"\1\s*\)')
STRING_LITERAL_RE = re.compile(r'"([^"\\]*(?:\\.[^"\\]*)*)"')
TEST_MARKER_RE = re.compile(r'#\[(?:cfg\(\s*test\s*\)|(?:[a-zA-Z_]\w*::)*test\b)')


def _is_test_rust_file(path: Path, text: str) -> tuple[bool, int]:
    """Return (is_test_file, start_offset_for_test_refs)."""
    if 'tests' in path.parts:
        return True, 0
    m = TEST_MARKER_RE.search(text)
    if m:
        return True, m.start()
    return False, len(text)


def check(root: Path) -> tuple[list[str], int]:
    """Validate all docs/protocol/fixtures/*.json files and crate test references."""
    fixtures_dir = root / 'docs' / 'protocol' / 'fixtures'
    if not fixtures_dir.is_dir():
        return [f'docs/protocol/fixtures:1: directory not found (PRO-004, TST-012)'], 0

    fixtures = sorted(fixtures_dir.rglob('*.json'))
    if not fixtures:
        return [f'docs/protocol/fixtures:1: no JSON fixtures found (PRO-004, TST-012)'], 0

    errors: list[str] = []
    for fpath in fixtures:
        rel = fpath.relative_to(root).as_posix()
        try:
            json.loads(fpath.read_text(encoding='utf-8'))
        except (OSError, UnicodeError, json.JSONDecodeError) as exc:
            errors.append(f'{rel}:1: invalid JSON fixture: {exc} (PRO-004, TST-012)')

    crates_dir = root / 'crates'
    if not crates_dir.is_dir():
        errors.append('crates:1: directory not found (PRO-004, TST-012)')
        return errors, len(fixtures)

    referenced_resolved: set[Path] = set()
    referenced_literals: list[str] = []

    scan_dirs = [d for d in (crates_dir, root / 'server') if d.is_dir()]
    for base_dir in scan_dirs:
        for rs_path in sorted(base_dir.rglob('*.rs')):
            if 'target' in rs_path.parts:
                continue
            text = rs_path.read_text(encoding='utf-8', errors='replace')
            rs_rel = rs_path.relative_to(root).as_posix()

            for m in INCLUDE_STR_RE.finditer(text):
                inc_target = m.group(2)
                if 'fixtures' not in inc_target:
                    continue
                line = text[:m.start()].count('\n') + 1
                resolved = (rs_path.parent / inc_target).resolve()
                if not resolved.is_file():
                    errors.append(
                        f'{rs_rel}:{line}: include_str! fixture does not exist: {inc_target} (PRO-004, TST-012)'
                    )
                elif base_dir == crates_dir:
                    is_test, test_start = _is_test_rust_file(rs_path, text)
                    if is_test and m.start() >= test_start:
                        referenced_resolved.add(resolved)

            if base_dir == crates_dir:
                is_test, test_start = _is_test_rust_file(rs_path, text)
                if is_test:
                    test_slice = text[test_start:]
                    for sm in STRING_LITERAL_RE.finditer(test_slice):
                        val = sm.group(1)
                        if 'fixtures' in val:
                            referenced_literals.append(val.replace('\\', '/'))

    for fpath in fixtures:
        rel = fpath.relative_to(root).as_posix()
        sub_after_protocol = fpath.relative_to(root / 'docs' / 'protocol').as_posix()
        resolved_fixture = fpath.resolve()
        in_resolved = resolved_fixture in referenced_resolved
        in_literals = any(
            lit.endswith(f'/{sub_after_protocol}') or lit == sub_after_protocol or lit == rel
            for lit in referenced_literals
        )
        if not (in_resolved or in_literals):
            errors.append(
                f'{rel}:1: protocol fixture is not referenced by any test under crates/ (PRO-004, TST-012)'
            )

    return errors, len(fixtures)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')
    args = parser.parse_args()

    root = args.root.resolve()
    if not root.is_dir():
        print(f'{args.root}:1: not a directory')
        return 1

    errors, count = check(root)
    if errors:
        print('\n'.join(errors))
        return 1
    print(f'protocol fixtures OK: {count} fixtures valid and test-referenced')
    return 0


if __name__ == '__main__':
    sys.exit(main())
