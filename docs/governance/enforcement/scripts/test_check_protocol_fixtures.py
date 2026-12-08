import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_protocol_fixtures.py')


class ProtocolFixturesTests(unittest.TestCase):
    def make_repo(self, root: Path):
        (root / 'docs' / 'protocol' / 'fixtures' / 'ws').mkdir(parents=True)
        (root / 'crates' / 'relay-protocol' / 'src').mkdir(parents=True)
        (root / 'crates' / 'relay-protocol' / 'tests').mkdir(parents=True)
        (root / 'docs' / 'protocol' / 'fixtures' / 'ws' / 'ping.json').write_text(
            '{"version": 1, "type": "ping"}\n',
            encoding='utf-8',
        )
        (root / 'crates' / 'relay-protocol' / 'src' / 'lib.rs').write_text(
            '#[cfg(test)]\nmod tests {\n    const P: &str = include_str!("../../../docs/protocol/fixtures/ws/ping.json");\n}\n',
            encoding='utf-8',
        )

    def run_checker(self, root: Path):
        return subprocess.run(
            [sys.executable, str(SCRIPT)],
            cwd=root,
            capture_output=True,
            text=True,
        )

    def test_valid_referenced_fixture_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('protocol fixtures OK', res.stdout)

    def test_invalid_json_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / 'docs' / 'protocol' / 'fixtures' / 'ws' / 'ping.json').write_text(
                '{not valid json',
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('ping.json', res.stdout)

    def test_unreferenced_fixture_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / 'docs' / 'protocol' / 'fixtures' / 'ws' / 'orphan.json').write_text(
                '{"ok": true}\n',
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('orphan.json', res.stdout)

    def test_missing_include_str_target_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / 'crates' / 'relay-protocol' / 'tests' / 'extra.rs').write_text(
                '#[test]\nfn check() { let _ = include_str!("../../../docs/protocol/fixtures/ws/missing.json"); }\n',
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('missing.json', res.stdout)

    def test_path_string_in_integration_test_counts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / 'docs' / 'protocol' / 'fixtures' / 'ws' / 'hello.json').write_text(
                '{"hello": 1}\n',
                encoding='utf-8',
            )
            (root / 'crates' / 'relay-protocol' / 'tests' / 'fixtures_test.rs').write_text(
                '#[test]\nfn reads_path() { let _ = "docs/protocol/fixtures/ws/hello.json"; }\n',
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_non_test_production_reference_does_not_count(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root)
            (root / 'docs' / 'protocol' / 'fixtures' / 'ws' / 'prod_only.json').write_text(
                '{"prod": true}\n',
                encoding='utf-8',
            )
            (root / 'crates' / 'relay-protocol' / 'src' / 'prod.rs').write_text(
                'pub const X: &str = "docs/protocol/fixtures/ws/prod_only.json";\n',
                encoding='utf-8',
            )

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('prod_only.json', res.stdout)


if __name__ == '__main__':
    unittest.main()
