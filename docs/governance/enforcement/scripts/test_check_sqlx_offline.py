import json
import subprocess
import sys
import tempfile
import unittest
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
