import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_commit_messages.py')


class CommitMessagesTests(unittest.TestCase):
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
        (root / 'file.txt').write_text('0\n', encoding='utf-8')
        git('add', 'file.txt')
        git('commit', '-m', 'chore(repo): init (WF-005)')
        git('checkout', '-b', 'feat/branch')
        return git

    def run_checker(self, root: Path, rev_range: str = 'main..HEAD'):
        return subprocess.run(
            [sys.executable, str(SCRIPT), rev_range],
            cwd=root,
            capture_output=True,
            text=True,
        )

    def test_valid_conventional_commits_with_rule_and_adr_ids_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'file.txt').write_text('1\n', encoding='utf-8')
            git('commit', '-am', 'feat(auth): add login endpoint (SEC-003, WF-005)')
            (root / 'file.txt').write_text('2\n', encoding='utf-8')
            git('commit', '-am', 'docs(adr): accept ADR-023 (ADR-023, DEC-001)')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('commit messages OK: 2', res.stdout)

    def test_missing_scope_or_bad_type_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'file.txt').write_text('1\n', encoding='utf-8')
            git('commit', '-am', 'wip: temp work (WF-005)')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('Conventional Commits', res.stdout)

    def test_missing_rule_or_adr_id_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'file.txt').write_text('1\n', encoding='utf-8')
            git('commit', '-am', 'feat(mobile): finish shell without rule citation')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('rule/ADR ID', res.stdout)

    def test_merge_commits_are_exempt(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'a.txt').write_text('a\n', encoding='utf-8')
            git('add', 'a.txt')
            git('commit', '-m', 'feat(core): branch work (ARC-001)')

            git('checkout', 'main')
            (root / 'b.txt').write_text('b\n', encoding='utf-8')
            git('add', 'b.txt')
            git('commit', '-m', 'chore(repo): main work (WF-005)')
            git('merge', '--no-ff', 'feat/branch', '-m', 'Merge branch feat/branch into main')

            res = self.run_checker(root, 'main~1..main')
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('commit messages OK: 1', res.stdout)

    def run_subject_checker(self, subject: str):
        return subprocess.run(
            [sys.executable, str(SCRIPT), '--subject', subject],
            capture_output=True,
            text=True,
        )

    def test_invalid_range_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.init_repo(root)

            res = self.run_checker(root, 'missing-ref..HEAD')
            self.assertEqual(res.returncode, 1)

    def test_subject_mode_passes_valid_subjects(self):
        for subject in (
            'feat(auth): add login endpoint (SEC-003, WF-005)',
            'docs(adr): accept `ADR-023` (ADR-023, DEC-001)',
        ):
            res = self.run_subject_checker(subject)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('commit subject OK: 1', res.stdout)

    def test_subject_mode_fails_bad_conventional_format(self):
        for subject in ('wip: temp work (WF-005)', '-leading dash (WF-005)', ''):
            res = self.run_subject_checker(subject)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('Conventional Commits', res.stdout)

    def test_subject_mode_fails_missing_rule_or_adr_id(self):
        res = self.run_subject_checker('feat(mobile): finish shell without rule citation')
        self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
        self.assertIn('rule/ADR ID', res.stdout)

    def test_subject_mode_rejects_surrounding_backticks_with_clear_message(self):
        res = self.run_subject_checker('`feat(x): y (WF-005)`')
        self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
        self.assertIn('remove the surrounding backticks', res.stdout)

    def test_cli_requires_exactly_one_of_range_or_subject(self):
        neither = subprocess.run([sys.executable, str(SCRIPT)], capture_output=True, text=True)
        self.assertEqual(neither.returncode, 2)
        both = subprocess.run(
            [sys.executable, str(SCRIPT), '--subject', 'feat(a): b (WF-005)', 'main..HEAD'],
            capture_output=True,
            text=True,
        )
        self.assertEqual(both.returncode, 2)


if __name__ == '__main__':
    unittest.main()
