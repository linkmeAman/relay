import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_protected_paths.py')


class ProtectedPathsTests(unittest.TestCase):
    def init_repo(self, root: Path):
        def git(*args):
            return subprocess.run(
                ['git', '-C', str(root), *args],
                check=True,
                capture_output=True,
                text=True,
            )

        git('init', '-b', 'main')
        git('config', 'user.email', 'test@example.com')
        git('config', 'user.name', 'Test')
        (root / 'prj-docs').mkdir(parents=True)
        (root / 'prj-docs' / '01_project_plan.md').write_text('baseline\n', encoding='utf-8')
        (root / 'crates' / 'relay-bridge' / 'src' / 'api').mkdir(parents=True)
        (root / 'crates' / 'relay-bridge' / 'src' / 'api' / 'account.rs').write_text('pub fn ping() {}\n', encoding='utf-8')
        (root / 'crates' / 'relay-bridge' / 'src' / 'frb_generated.rs').write_text('// gen\n', encoding='utf-8')
        (root / 'apps' / 'mobile' / 'lib' / 'bridge' / 'generated').mkdir(parents=True)
        (root / 'apps' / 'mobile' / 'lib' / 'bridge' / 'generated' / 'api.dart').write_text('// gen\n', encoding='utf-8')
        (root / 'README.md').write_text('ok\n', encoding='utf-8')
        git('add', '.')
        git('commit', '-m', 'chore(repo): baseline (WF-031)')
        git('checkout', '-b', 'feat/test')
        return git

    def run_checker(self, root: Path, base_ref: str = 'main'):
        return subprocess.run(
            [sys.executable, str(SCRIPT), base_ref],
            cwd=root,
            capture_output=True,
            text=True,
        )

    def test_clean_non_protected_diff_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'README.md').write_text('updated\n', encoding='utf-8')
            git('add', 'README.md')
            git('commit', '-m', 'docs(repo): update readme (WF-014)')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('protected paths OK', res.stdout)

    def test_prj_docs_edit_always_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'prj-docs' / '01_project_plan.md').write_text('edited\n', encoding='utf-8')
            (root / 'crates' / 'relay-bridge' / 'src' / 'api' / 'account.rs').write_text('pub fn pong() {}\n', encoding='utf-8')
            git('add', '.')
            git('commit', '-m', 'docs(plan): edit prj-docs (WF-031)')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('prj-docs/01_project_plan.md', res.stdout)

    def test_generated_bridge_without_api_change_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'apps' / 'mobile' / 'lib' / 'bridge' / 'generated' / 'api.dart').write_text('// hand edit\n', encoding='utf-8')
            (root / 'crates' / 'relay-bridge' / 'src' / 'frb_generated.rs').write_text('// hand edit\n', encoding='utf-8')
            git('add', '.')
            git('commit', '-m', 'chore(bridge): hand edit generated (WF-033)')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('apps/mobile/lib/bridge/generated/api.dart', res.stdout)
            self.assertIn('crates/relay-bridge/src/frb_generated.rs', res.stdout)

    def test_generated_bridge_with_api_change_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'crates' / 'relay-bridge' / 'src' / 'api' / 'account.rs').write_text('pub fn v2() {}\n', encoding='utf-8')
            (root / 'apps' / 'mobile' / 'lib' / 'bridge' / 'generated' / 'api.dart').write_text('// regen\n', encoding='utf-8')
            (root / 'crates' / 'relay-bridge' / 'src' / 'frb_generated.rs').write_text('// regen\n', encoding='utf-8')
            git('add', '.')
            git('commit', '-m', 'feat(bridge): regenerate bindings (WF-026, CE-017)')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('protected paths OK', res.stdout)

    def test_invalid_base_ref_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.init_repo(root)

            res = self.run_checker(root, 'nonexistent-ref')
            self.assertEqual(res.returncode, 1)


if __name__ == '__main__':
    unittest.main()
