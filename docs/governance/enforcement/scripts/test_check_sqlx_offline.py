import json
import subprocess
import sys
import tempfile
import unittest
from itertools import product
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_sqlx_offline.py')


class SqlxOfflineTests(unittest.TestCase):
    def make_repo(self, root: Path, sqlx_under_server: bool = False):
        mig = root / 'server' / 'relay-server' / 'migrations'
        mig.mkdir(parents=True)
        (mig / '0001_init.sql').write_text(
            'CREATE TABLE users (\n    id uuid PRIMARY KEY,\n    handle text NOT NULL\n);\n',
            encoding='utf-8',
        )
        pg = root / 'server' / 'relay-server' / 'src' / 'infrastructure' / 'postgres'
        pg.mkdir(parents=True)
        (pg / 'users.rs').write_text(
            'async fn get_user() {\n'
            '    // sqlx::query!("SELECT 1") in comment must be ignored\n'
            '    let _doc = "sqlx::query!() in string must be ignored";\n'
            '    let _ = sqlx::query!("SELECT id FROM users WHERE id = $1", id);\n'
            '}\n',
            encoding='utf-8',
        )
        sqlx_dir = (root / 'server' / 'relay-server' / '.sqlx') if sqlx_under_server else (root / '.sqlx')
        sqlx_dir.mkdir(parents=True)
        (sqlx_dir / 'query-1111.json').write_text(
            json.dumps({
                'db_name': 'PostgreSQL',
                'query': 'SELECT id FROM users WHERE id = $1',
                'describe': {
                    'columns': [
                        {'name': 'id', 'origin': {'Table': {'table': 'users', 'name': 'id'}}},
                    ],
                },
            }),
            encoding='utf-8',
        )

    def run_checker(self, root: Path):
        return subprocess.run(
            [sys.executable, str(SCRIPT)],
            cwd=root,
            capture_output=True,
            text=True,
        )

    def test_valid_macro_and_sqlx_count_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('sqlx offline heuristic OK', res.stdout)

    def test_server_subdir_sqlx_also_supported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, sqlx_under_server=True)

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_missing_sqlx_file_for_macro_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            pg = root / 'server' / 'relay-server' / 'src' / 'infrastructure' / 'postgres'
            (pg / 'extra.rs').write_text(
                'fn f() { let _ = sqlx::query_as!(Row, "SELECT id FROM users"); }\n'
                'fn g() { let _ = sqlx::query_scalar!("SELECT count(*) FROM users"); }\n',
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('3', res.stdout)
            self.assertIn('1', res.stdout)

    def test_unknown_table_in_sqlx_query_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / '.sqlx' / 'query-2222.json').write_text(
                json.dumps({
                    'db_name': 'PostgreSQL',
                    'query': 'SELECT id FROM ghost_table WHERE id = $1',
                    'describe': {'columns': [{'name': 'id', 'origin': 'Expression'}]},
                }),
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('ghost_table', res.stdout)

    def test_cte_forms_preserve_unknown_table_detection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            for materialization, recursive, join in product(
                ('', ' MATERIALIZED', ' NOT MATERIALIZED'),
                ('', ' RECURSIVE'),
                ('', ' JOIN ghost_table ON true'),
            ):
                query = (
                    f'WITH{recursive} touched AS{materialization} '
                    '(SELECT id, handle FROM users), '
                    f'next_above AS{materialization} (SELECT * FROM touched) '
                    f'SELECT * FROM touched JOIN next_above ON true{join}'
                )
                for sql in (query, query.lower(), query.swapcase().replace(' ', '\n')):
                    with self.subTest(sql=sql):
                        (root / '.sqlx' / 'query-1111.json').write_text(
                            json.dumps({'query': sql, 'describe': {'columns': []}}),
                            encoding='utf-8',
                        )
                        res = self.run_checker(root)
                        self.assertEqual(res.returncode, int(bool(join)), res.stdout + res.stderr)
                        self.assertEqual(res.stdout.count('unknown table'), int(bool(join)), res.stdout)
                        if join:
                            self.assertIn('unknown table `ghost_table`', res.stdout)

    def test_table_function_does_not_hide_unknown_table(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / '.sqlx' / 'query-1111.json').write_text(
                json.dumps({'query': 'SELECT count(*) FROM ghost_table, ghost_table(id) AS (value uuid)'}),
                encoding='utf-8',
            )
            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('unknown table `ghost_table`', res.stdout)

    def test_invalid_cte_headers_do_not_hide_unknown_tables(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            for header in (
                'AS NOT', 'AS NOTMATERIALIZED', 'AS IMMATERIALIZED',
                'AS MATERIALIZED EXTRA', 'AS MATERIALIZED NOT',
                '() AS', '(a,) AS', '(a + b) AS',
            ):
                with self.subTest(header=header):
                    (root / '.sqlx' / 'query-1111.json').write_text(
                        json.dumps({'query': f'WITH ghost_table {header} (SELECT id FROM users) '
                                            'SELECT * FROM ghost_table'}),
                        encoding='utf-8',
                    )
                    res = self.run_checker(root)
                    self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
                    self.assertIn('unknown table `ghost_table`', res.stdout)

    def test_unknown_table_in_describe_origin_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / '.sqlx' / 'query-1111.json').write_text(
                json.dumps({
                    'db_name': 'PostgreSQL',
                    'query': 'SELECT id FROM users',
                    'describe': {
                        'columns': [
                            {'name': 'id', 'origin': {'Table': {'table': 'dropped_table', 'name': 'id'}}},
                        ],
                    },
                }),
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('dropped_table', res.stdout)

    def test_sql_clauses_do_update_for_update_lateral_and_cte_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / '.sqlx' / 'query-1111.json').write_text(
                json.dumps({
                    'db_name': 'PostgreSQL',
                    'query': (
                        'WITH active AS (SELECT id FROM users) '
                        'INSERT INTO users (id, handle) '
                        'SELECT a.id, u.handle FROM active a '
                        'JOIN users u ON u.id = a.id '
                        'LEFT JOIN LATERAL (SELECT id FROM users LIMIT 1) l ON true '
                        'ON CONFLICT (id) DO UPDATE SET handle = EXCLUDED.handle '
                        'FOR UPDATE SKIP LOCKED'
                    ),
                    'describe': {'columns': []},
                }),
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)


if __name__ == '__main__':
    unittest.main()
