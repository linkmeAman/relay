import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_rules_format.py')
RULE = '''### DEC-001 — A title
- **Level:** MUST
- **Rule:** Something MUST happen.
- **Why:** A reason.
- **Source:** doc 01 §1
- **Enforced by:** ci:check; review:Does it work?
- **Gate:** G0
'''
FILE = '# Title\n\nScope\n\n## Rules\n\n' + RULE + '\n## New decisions introduced by this file\n- None.\n'


class FormatTests(unittest.TestCase):
    def run_checker(self, files):
        with tempfile.TemporaryDirectory() as tmp:
            for name, content in files.items():
                (Path(tmp) / name).write_text(content, encoding='utf-8')
            return subprocess.run([sys.executable, str(SCRIPT), tmp], capture_output=True, text=True)

    def check_invalid(self, content, message, name='01_rules.md'):
        result = self.run_checker({name: content})
        self.assertEqual(result.returncode, 1, result.stdout + result.stderr)
        self.assertIn(message, result.stdout)
        self.assertRegex(result.stdout, r'\S+:\d+: ')

    def test_valid(self):
        result = self.run_checker({'01_rules.md': FILE})
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(result.stdout.strip(), 'rules OK: 1 rules in 1 files')

    def test_review_question_with_commas(self):
        content = FILE.replace('review:Does it work?', 'review:Are A, B, and C covered?')
        self.assertEqual(self.run_checker({'01_rules.md': content}).returncode, 0)

    def test_unknown_numbered_file(self):
        self.check_invalid(FILE, 'unknown', '14_rules.md')

    def test_readme_has_no_rules(self):
        self.check_invalid(FILE, 'README', '00_README.md')

    def test_heading_and_ids(self):
        for old, new, message in [
            ('DEC-001 —', 'ARC-001 —', 'prefix'),
            ('DEC-001 —', 'DEC-01 —', 'malformed'),
            ('DEC-001 —', 'DEC-001 -', 'malformed'),
            ('DEC-001 — A title', 'DEC-001 — ', 'malformed'),
            ('DEC-001 —', 'DEC-002 —', 'sequential'),
        ]:
            with self.subTest(new=new):
                self.check_invalid(FILE.replace(old, new), message)
        self.check_invalid(FILE.replace(RULE, RULE + RULE), 'duplicate')
        result = self.run_checker({'01_a.md': FILE, '01_b.md': FILE})
        self.assertEqual(result.returncode, 1)
        self.assertIn('duplicate', result.stdout)

    def test_required_fields(self):
        for field, value in [('Level', 'MUST'), ('Rule', 'Something MUST happen.'),
                             ('Why', 'A reason.'), ('Source', 'doc 01 §1'),
                             ('Enforced by', 'ci:check; review:Does it work?'), ('Gate', 'G0')]:
            with self.subTest(field=field):
                self.check_invalid(FILE.replace(f'- **{field}:** {value}\n', ''), field)
                self.check_invalid(FILE.replace(f'- **{field}:** {value}', f'- **{field}:** '), field)
        self.check_invalid(FILE.replace('- **Level:** MUST\n- **Rule:** Something MUST happen.',
                                        '- **Rule:** Something MUST happen.\n- **Level:** MUST'), 'order')

    def test_values(self):
        for old, new, message in [('Level:** MUST', 'Level:** MAY', 'Level'),
                                  ('Gate:** G0', 'Gate:** G9', 'Gate'),
                                  ('Source:** doc 01 §1', 'Source:** unknown', 'Source'),
                                  ('ci:check; review:Does it work?', 'ci:check; invalid:thing', 'Enforced by')]:
            with self.subTest(new=new):
                self.check_invalid(FILE.replace(old, new), message)

    def test_decisions_section_and_gov(self):
        self.check_invalid(FILE.replace('## New decisions introduced by this file', '## Other'), 'New decisions')
        self.check_invalid(FILE.replace('doc 01 §1', 'GOV'), 'DEC-001')
        valid = FILE.replace('doc 01 §1', 'GOV').replace('- None.', '- DEC-001: reason.')
        self.assertEqual(self.run_checker({'01_rules.md': valid}).returncode, 0)

    def test_fenced_examples_ignored(self):
        readme = '# README\n```markdown\n' + RULE + '```\n'
        result = self.run_checker({'00_README.md': readme, '01_rules.md': FILE})
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertIn('1 rules in 2 files', result.stdout)

    def test_waivers(self):
        header = '| Rule ID | Reason | Owner | Granted | Expires at gate | Status |\n| --- | --- | --- | --- | --- | --- |\n'
        result = self.run_checker({'01_rules.md': FILE, 'waivers.md': header + '| DEC-999 | x | x | x | G1 | active |\n'})
        self.assertEqual(result.returncode, 1)
        self.assertIn('DEC-999', result.stdout)
        sec = FILE.replace('DEC-001', 'SEC-001')
        result = self.run_checker({'09_rules.md': sec, 'waivers.md': header + '| SEC-001 | x | x | x | G1 | active |\n'})
        self.assertEqual(result.returncode, 1)
        self.assertIn('SEC-001', result.stdout)
        sec_should = sec.replace('Level:** MUST', 'Level:** SHOULD')
        result = self.run_checker({'09_rules.md': sec_should, 'waivers.md': header + '| SEC-001 | x | x | x | G1 | active |\n'})
        self.assertEqual(result.returncode, 0, result.stdout)
        result = self.run_checker({'01_rules.md': FILE, 'waivers.md': header + '| (none) | | | | | |\n| DEC-001 | x | x | x | G1 | active |\n'})
        self.assertEqual(result.returncode, 0, result.stdout)


if __name__ == '__main__':
    unittest.main()
