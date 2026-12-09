import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_todos.py')


class CheckTodosTests(unittest.TestCase):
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
        return git

    def run_checker(self, root: Path, *extra_args: str):
        return subprocess.run(
            [sys.executable, str(SCRIPT), *extra_args],
            cwd=root,
            capture_output=True,
            text=True,
        )

    def test_tracked_todo_and_fixme_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'src').mkdir(parents=True)
            (root / 'src' / 'lib.rs').write_text(
                '// TODO(#123): finish retry\n'
                '// TODO(ADR-016): persist acked seq\n'
                '// FIXME(#42): handle edge case\n'
                '// FIXME(ADR-001): revisit limit\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(res.stdout.strip(), 'todo check OK: 1 files scanned')

    def test_untracked_todo_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'src').mkdir(parents=True)
            (root / 'src' / 'main.rs').write_text(
                'fn main() {\n'
                '    // TODO: add logging\n'
                '    // TODO (#123): space breaks immediate ref\n'
                '    // TODO(#): missing number\n'
                '    // TODO(ADR-): missing number\n'
                '    // TODO(bob): not a valid ref\n'
                '}\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    'src/main.rs:2: untracked TODO/FIXME (WF-029)',
                    'src/main.rs:3: untracked TODO/FIXME (WF-029)',
                    'src/main.rs:4: untracked TODO/FIXME (WF-029)',
                    'src/main.rs:5: untracked TODO/FIXME (WF-029)',
                    'src/main.rs:6: untracked TODO/FIXME (WF-029)',
                ],
            )

    def test_untracked_fixme_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'app.py').write_text(
                '# FIXME: broken timeout\n'
                '# FIXME later\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertEqual(
                res.stdout.strip().splitlines(),
                [
                    'app.py:1: untracked TODO/FIXME (WF-029)',
                    'app.py:2: untracked TODO/FIXME (WF-029)',
                ],
            )

    def test_word_boundaries_not_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'words.rs').write_text(
                '// TODOS: plural\n'
                'let todo_list = vec![];\n'
                'const TODO_LIST: &str = "ok";\n'
                'let my_todo = 1;\n'
                'let x = value.toDouble();\n'
                '// ci:todo-check\n'
                '// FIXMEs are ignored when plural\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(res.stdout.strip(), 'todo check OK: 1 files scanned')

    def test_skipped_paths_and_binaries(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)

            files = {
                'prj-docs/01_project_plan.md': '// TODO: baseline spec\n',
                'apps/mobile/lib/bridge/generated/api.dart': '// TODO: generated\n',
                'crates/relay-bridge/src/frb_generated.rs': '// FIXME: generated\n',
                'Cargo.lock': '# TODO: lockfile\n',
                'apps/mobile/pubspec.lock': '# FIXME: lockfile\n',
                'package-lock.json': '{"note": "TODO: lockfile"}\n',
                'docs/governance/13_workflow.md': (
                    '### WF-029 — No TODO or FIXME without an issue or ADR reference\n'
                    '- **Rule:** Must not contain `TODO` or `FIXME` comments '
                    '(such as `TODO(#123):` or `TODO(ADR-NNN):`).\n'
                    '- **WF-029:** Prohibits `TODO` or `FIXME` comments.\n'
                ),
                'docs/governance/enforcement/scripts/fixtures/sample.txt': '// TODO: fixture\n',
                'docs/governance/enforcement/scripts/check_todos.py': 'MSG = "untracked TODO/FIXME"\n',
                'docs/governance/enforcement/scripts/test_check_todos.py': 'BAD = "// TODO: test"\n',
                'clean.rs': 'pub fn ok() {}\n',
            }
            for rel, content in files.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding='utf-8')

            png = root / 'assets' / 'logo.png'
            png.parent.mkdir(parents=True, exist_ok=True)
            png.write_bytes(b'\x89PNG\r\n\x1a\nTODO\x00FIXME')

            bin_blob = root / 'assets' / 'data.dat'
            bin_blob.write_bytes(b'\x00\x01\x02TODO: binary')

            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(res.stdout.strip(), 'todo check OK: 2 files scanned')

    def test_governance_markdown_comment_and_marker_flagged_unless_tracked(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            gov = root / 'docs' / 'governance'
            gov.mkdir(parents=True)
            (gov / 'notes.md').write_text(
                '### WF-029 — No TODO or FIXME rule text\n'
                '<!-- TODO: finish this section -->\n'
                'TODO: fill table\n'
                '<!-- TODO(#99): tracked comment ok -->\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertEqual(
                res.stdout.strip().splitlines(),
                [
                    'docs/governance/notes.md:2: untracked TODO/FIXME (WF-029)',
                    'docs/governance/notes.md:3: untracked TODO/FIXME (WF-029)',
                ],
            )

    def test_untracked_git_files_are_not_scanned(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / 'tracked.rs').write_text('pub fn ok() {}\n', encoding='utf-8')
            git('add', 'tracked.rs')
            (root / 'untracked.rs').write_text('// TODO: local scratch\n', encoding='utf-8')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(res.stdout.strip(), 'todo check OK: 1 files scanned')

    def test_missing_root_exits_one(self):
        with tempfile.TemporaryDirectory() as tmp:
            res = subprocess.run(
                [sys.executable, str(SCRIPT), '--root', str(Path(tmp) / 'missing')],
                capture_output=True,
                text=True,
            )
            self.assertEqual(res.returncode, 1)


if __name__ == '__main__':
    unittest.main()
