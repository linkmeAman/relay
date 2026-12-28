#!/usr/bin/env python3
"""Exercise release ref validation and shared cache key selection."""
import os
import re
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2]


def block(path, start, end):
    text = (ROOT / path).read_text().split(start, 1)[1].split(end, 1)[0]
    return textwrap.dedent(text)


class ReleaseWorkflowTest(unittest.TestCase):
    def test_actions_are_pinned(self):
        """Every outside action names one exact commit, with its version as a comment (SEC-032)."""
        files = [f for d in ('.github/workflows', '.github/actions') for f in (ROOT / d).rglob('*.y*ml')]
        self.assertGreater(len(files), 5)
        loose = [f'{f.name}: {line.strip()}' for f in files for line in f.read_text().splitlines()
                 if re.match(r'\s*(- )?uses:\s', line) and not re.search(r'uses: (\./\S+|\S+@[0-9a-f]{40} # \S+)$', line)]
        self.assertEqual(loose, [])

    def test_validation(self):
        script = block('.github/workflows/release-android.yml', '          DRY_RUN: ${{ inputs.dry_run }}\n        run: |\n', '      - uses: actions/upload-artifact@')
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'apps/mobile').mkdir(parents=True)
            (root / 'apps/mobile/pubspec.yaml').write_text('version: 1.2.3+4\n')
            (root / '.github/scripts').mkdir(parents=True)
            (root / '.github/scripts/changelog_section.sh').write_text('test "$1" = 1.2.3\n')
            (root / 'git').write_text('#!/bin/sh\ncase "$1" in merge-base) exit 0;; rev-parse) echo same;; esac\n')
            (root / 'git').chmod(0o755)
            env = dict(os.environ, PATH=f'{root}:' + os.environ['PATH'], RUNNER_TEMP=tmp,
                       GITHUB_OUTPUT=str(root / 'output'), EVENT='workflow_dispatch',
                       REF='refs/heads/main', REF_NAME='main', DRY_RUN='true')
            def run(**changes):
                return subprocess.run(['bash', '-e', '-c', script], cwd=root,
                                      env=env | changes, capture_output=True).returncode
            self.assertEqual(run(), 0)
            self.assertNotEqual(run(REF='refs/heads/other'), 0)
            self.assertNotEqual(run(DRY_RUN='false'), 0)
            self.assertEqual(run(EVENT='push', REF_NAME='v1.2.3'), 0)
            self.assertNotEqual(run(EVENT='push', REF_NAME='v1.2.4'), 0)
            (root / '.github/scripts/changelog_section.sh').write_text('exit 1\n')
            self.assertNotEqual(run(), 0)

    def test_cache_keys_are_shared_and_abi_specific(self):
        script = block('.github/actions/release-cache/action.yml', '      run: |\n', '    - if: inputs.save')
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'output'
            env = dict(os.environ, KIND='target', ABI='arm64-v8a', OS='Linux', ARCH='X64',
                       CARGO_LOCK='cargo', PUB_LOCK='pub', GRADLE_FILES='gradle',
                       GITHUB_WORKSPACE=tmp, RUNNER_TOOL_CACHE=tmp, GITHUB_OUTPUT=str(output))
            subprocess.run(['bash', '-e', '-c', script], env=env, check=True)
            first = output.read_text()
            output.unlink()
            subprocess.run(['bash', '-e', '-c', script], env=env | {'ABI': 'x86_64'}, check=True)
            self.assertIn('rust-1.100.1-ndk-28.2.13676358-arm64-v8a-cargo', first)
            self.assertIn('x86_64-cargo', output.read_text())
            self.assertNotEqual(first, output.read_text())
            self.assertNotEqual(subprocess.run(['bash', '-e', '-c', script], env=env | {'KIND': 'unknown'}).returncode, 0)

    def test_release_workflow_keeps_taste_disabled(self):
        workflow = (ROOT / '.github/workflows/release-android.yml').read_text()
        self.assertNotIn('RELAY_TASTE', workflow)
        self.assertNotIn('.taste', workflow)

    def test_signing_secrets_only_reach_the_job_in_the_release_environment(self):
        workflow = (ROOT / '.github/workflows/release-android.yml').read_text()
        jobs = re.split(r'^  (?=[a-z-]+:$)', workflow.split('\njobs:\n', 1)[1], flags=re.MULTILINE)
        self.assertEqual([job.split(':', 1)[0] for job in jobs if 'secrets.' in job], ['build-apk'])
        self.assertEqual([job.split(':', 1)[0] for job in jobs if '    environment: release\n' in job], ['build-apk'])

    def test_files_per_processor_type_keep_the_build_number(self):
        workflow = (ROOT / '.github/workflows/release-android.yml').read_text()
        builds = [line for line in workflow.splitlines() if '--split-per-abi' in line]
        self.assertEqual(len(builds), 1)
        self.assertIn('-P force-version-code-ignoring-abi=true', builds[0])


if __name__ == '__main__':
    unittest.main()
