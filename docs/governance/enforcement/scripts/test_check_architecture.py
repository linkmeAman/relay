import json
import subprocess
import sys
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_architecture.py')
FIXTURE = Path(__file__).with_name('fixtures') / 'cargo_metadata_valid.json'


class ArchitectureTests(unittest.TestCase):
    def setUp(self):
        self.metadata = json.loads(FIXTURE.read_text())

    def check(self, expected, message):
        result = subprocess.run([sys.executable, str(SCRIPT)], input=json.dumps(self.metadata),
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
        self.assertIn(message, result.stdout)

    def dependency(self, package, name, kind=None):
        next(p for p in self.metadata['packages'] if p['name'] == package)['dependencies'].append(
            {'name': name, 'kind': kind})

    def test_valid_file_argument(self):
        result = subprocess.run([sys.executable, str(SCRIPT), str(FIXTURE)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.strip(), 'architecture OK: 5 crates checked')

    def test_forbidden_dependencies(self):
        for package, dep in [('relay-domain', 'tokio'), ('relay-bridge', 'relay-storage'),
                             ('relay-server', 'rusqlite')]:
            with self.subTest(package=package):
                self.setUp()
                self.dependency(package, dep)
                self.check(1, f'{package}: forbidden dependency {dep} (')

    def test_dev_dependency_exemption(self):
        self.dependency('relay-domain', 'tokio', 'dev')
        self.check(0, 'architecture OK: 5 crates checked')

    def test_internal_dev_dependency_still_checked(self):
        self.dependency('relay-server', 'relay-storage', 'dev')
        self.check(1, 'relay-server: forbidden dependency relay-storage (not in internal dependency matrix)')

    def test_unknown_crate(self):
        self.metadata['workspace_members'].append('new')
        self.metadata['packages'].append({'id': 'new', 'name': 'relay-new', 'dependencies': []})
        self.check(1, 'add it to the matrix via ADR')

    def test_cycle(self):
        self.dependency('relay-domain', 'relay-protocol')
        self.check(1, 'cycle')

    def test_partial_workspace(self):
        self.metadata['workspace_members'] = ['domain', 'protocol']
        self.check(0, 'architecture OK: 2 crates checked')


if __name__ == '__main__':
    unittest.main()
