#!/usr/bin/env python3
"""Run-free heuristic check for SQLx offline query metadata in server/**.

Heuristic (does NOT replace live PostgreSQL verification):
1. Counts `sqlx::query!`, `sqlx::query_as!`, and `sqlx::query_scalar!` call sites
   in `server/**` (excluding comments/strings) and checks `macro_count <= sqlx_file_count`.
2. Verifies no `.sqlx/query-*.json` file references a table missing from
   `server/relay-server/migrations/*.sql` (via `describe.columns[].origin` and SQL clauses).

Authoritative CI check (requires PostgreSQL / DATABASE_URL):
`cargo sqlx prepare --workspace --check`

Rules: BE-035, TST-036, REL-017, WF-025.
"""
import argparse
import json
import re
import sys
from pathlib import Path

RUST_COMMENT_OR_STRING_RE = re.compile(
    r'//[^\n]*|/\*[\s\S]*?\*/|b?r(#*)"[\s\S]*?"\1|b?"(?:\\.|[^"\\])*"'
)
SQLX_MACRO_RE = re.compile(r'\bsqlx\s*::\s*(?:query|query_as|query_scalar)\s*!')
CREATE_TABLE_RE = re.compile(
    r'\bCREATE\s+TABLE\s+(?:IF\s+NOT\s+EXISTS\s+)?(?:[a-z_][a-z0-9_]*\.)?"?([a-z_][a-z0-9_]*)"?',
    re.IGNORECASE,
)
SQL_COMMENT_OR_STR_RE = re.compile(r"--[^\n]*|/\*[\s\S]*?\*/|'(?:''|[^'])*'")
CTE_NAME_RE = re.compile(
    r'(?:\bWITH\s+(?:RECURSIVE\s+)?|,\s*)([a-z_][a-z0-9_]*)'
    r'\s+AS(?:\s+(?:NOT\s+)?MATERIALIZED)?\s*\(',
    re.IGNORECASE,
)
SQL_TABLE_PATTERNS = (
    re.compile(r'\bINSERT\s+INTO\s+(?:[a-z_][a-z0-9_]*\.)?([a-z_][a-z0-9_]*)\b', re.IGNORECASE),
    re.compile(r'\bDELETE\s+FROM\s+(?:ONLY\s+)?(?:[a-z_][a-z0-9_]*\.)?([a-z_][a-z0-9_]*)\b', re.IGNORECASE),
    re.compile(
        r'\b(?:(?P<skip>FOR|DO)\s+)?UPDATE\s+(?:ONLY\s+)?(?:[a-z_][a-z0-9_]*\.)?([a-z_][a-z0-9_]*)\b(?!\s*\()',
        re.IGNORECASE,
    ),
    re.compile(
        r'\b(?:(?P<skip>DISTINCT)\s+)?FROM\s+(?:ONLY\s+|LATERAL\s+)?(?:[a-z_][a-z0-9_]*\.)?([a-z_][a-z0-9_]*)\b(?!\s*\()',
        re.IGNORECASE,
    ),
    re.compile(r'\bJOIN\s+(?:LATERAL\s+)?(?:[a-z_][a-z0-9_]*\.)?([a-z_][a-z0-9_]*)\b(?!\s*\()', re.IGNORECASE),
)


def strip_rust_comments_and_strings(source: str) -> str:
    """Replace Rust comments and string literals with spaces to preserve line count."""
    return RUST_COMMENT_OR_STRING_RE.sub(lambda m: ' ' * len(m.group(0)), source)


def strip_sql_comments_and_strings(sql: str) -> str:
    """Replace SQL comments and single-quoted strings with spaces."""
    return SQL_COMMENT_OR_STR_RE.sub(' ', sql)


def collect_migration_tables(root: Path) -> set[str]:
    """Extract CREATE TABLE names from server/relay-server/migrations/*.sql."""
    mig_dir = root / 'server' / 'relay-server' / 'migrations'
    tables: set[str] = set()
    if not mig_dir.is_dir():
        return tables
    for sql_file in sorted(mig_dir.glob('*.sql')):
        cleaned = strip_sql_comments_and_strings(sql_file.read_text(encoding='utf-8', errors='replace'))
        for m in CREATE_TABLE_RE.finditer(cleaned):
            tables.add(m.group(1).lower())
    return tables


def count_sqlx_macros(root: Path) -> int:
    """Count sqlx::query!/query_as!/query_scalar! invocations under server/**."""
    server_dir = root / 'server'
    if not server_dir.is_dir():
        return 0
    total = 0
    for rs_path in sorted(server_dir.rglob('*.rs')):
        if 'target' in rs_path.parts:
            continue
        cleaned = strip_rust_comments_and_strings(rs_path.read_text(encoding='utf-8', errors='replace'))
        total += len(SQLX_MACRO_RE.findall(cleaned))
    return total


def find_sqlx_files(root: Path) -> list[Path]:
    """Collect .sqlx/query-*.json metadata files from root and server/relay-server."""
    files: list[Path] = []
    for candidate in (root / '.sqlx', root / 'server' / 'relay-server' / '.sqlx'):
        if candidate.is_dir():
            files.extend(sorted(candidate.glob('query-*.json')))
    return files


def check(root: Path) -> tuple[list[str], int, int, int]:
    """Run SQLx offline heuristic checks. Returns (errors, macro_count, sqlx_count, table_count)."""
    errors: list[str] = []
    tables = collect_migration_tables(root)
    macro_count = count_sqlx_macros(root)
    sqlx_files = find_sqlx_files(root)
    sqlx_count = len(sqlx_files)

    if macro_count > 0 and not tables:
        errors.append('server/relay-server/migrations:1: no migration tables found for SQLx queries (BE-035, TST-036)')

    if macro_count > sqlx_count:
        errors.append(
            f'.sqlx:1: found {macro_count} sqlx query macros in server/ but only {sqlx_count} .sqlx/query-*.json files '
            '(run cargo sqlx prepare --workspace) (BE-035, TST-036, REL-017, WF-025)'
        )

    for qpath in sqlx_files:
        rel = qpath.relative_to(root).as_posix()
        try:
            data = json.loads(qpath.read_text(encoding='utf-8'))
        except (OSError, UnicodeError, json.JSONDecodeError) as exc:
            errors.append(f'{rel}:1: invalid SQLx metadata JSON: {exc} (BE-035, TST-036)')
            continue

        if not isinstance(data, dict):
            errors.append(f'{rel}:1: expected JSON object in SQLx metadata (BE-035, TST-036)')
            continue

        describe = data.get('describe')
        if isinstance(describe, dict):
            for col in describe.get('columns') or []:
                if not isinstance(col, dict):
                    continue
                origin = col.get('origin')
                if isinstance(origin, dict):
                    tbl_info = origin.get('Table')
                    if isinstance(tbl_info, dict) and tbl_info.get('table'):
                        tbl = str(tbl_info['table']).lower()
                        if tables and tbl not in tables:
                            errors.append(
                                f'{rel}:1: unknown table `{tbl}` in column origin (not in migrations/*.sql) '
                                '(BE-035, TST-036, REL-017)'
                            )

        query = data.get('query', '')
        if isinstance(query, str) and tables:
            cleaned_sql = strip_sql_comments_and_strings(query)
            ctes = {m.group(1).lower() for m in CTE_NAME_RE.finditer(cleaned_sql)}
            for pat in SQL_TABLE_PATTERNS:
                for m in pat.finditer(cleaned_sql):
                    if 'skip' in pat.groupindex and m.group('skip'):
                        continue
                    tbl = m.group(m.lastindex).lower()
                    if tbl in ('only', 'lateral'):
                        continue
                    if tbl not in tables and tbl not in ctes:
                        errors.append(
                            f'{rel}:1: unknown table `{tbl}` in SQLx query (not in migrations/*.sql) '
                            '(BE-035, TST-036, REL-017)'
                        )

    return errors, macro_count, sqlx_count, len(tables)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path('.'), help='repository root directory')
    args = parser.parse_args()

    root = args.root.resolve()
    if not root.is_dir():
        print(f'{args.root}:1: not a directory')
        return 1

    errors, macro_count, sqlx_count, table_count = check(root)
    if errors:
        print('\n'.join(errors))
        return 1
    print(
        f'sqlx offline heuristic OK: {macro_count} query macros <= {sqlx_count} .sqlx files, '
        f'{table_count} migration tables verified (authoritative: cargo sqlx prepare --workspace --check)'
    )
    return 0


if __name__ == '__main__':
    sys.exit(main())
