#!/usr/bin/env python3
"""Exercise the build number rule and the check of the finished APKs."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from apk_test_support import SIGNER, TYPES, make_apk, make_release, make_sdk

SCRIPT = Path(__file__).with_name('release_apks.py')
PUBSPEC = 'apps/mobile/pubspec.yaml'


class Base(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        (self.root / 'apps/mobile').mkdir(parents=True)

    def version(self, text):
        (self.root / PUBSPEC).write_text(f'name: relay\nversion: {text}\n')

    def run_script(self, *args, **env):
        done = subprocess.run([sys.executable, SCRIPT, *args], cwd=self.root, env=os.environ | env,
                              capture_output=True, text=True)
        self.assertNotIn('Traceback', done.stderr)
        return done

    def assert_refused(self, reason, done):
        self.assertEqual(done.returncode, 1, done.stdout)
        self.assertIn(reason, done.stderr)


class BuildNumberTest(Base):
    def setUp(self):
        super().setUp()
        self.git('init', '-q')
        for version, build in (('0.9.0', 5), ('0.10.0', 6)):
            self.release(version, build)

    def git(self, *args):
        subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false',
                        '-c', 'tag.gpgsign=false', *args], cwd=self.root, check=True, capture_output=True)

    def release(self, version, build):
        self.version(f'{version}+{build}')
        self.git('add', '.')
        self.git('commit', '-qm', version)
        self.git('tag', f'v{version}')

    def check(self, version):
        self.version(version)
        return self.run_script('build-number')

    def test_higher_number_passes(self):
        for version in ('0.11.0+7', '0.11.0-beta.1+999'):
            self.assertEqual(self.check(version).returncode, 0, version)

    def test_dry_run_after_the_release_passes(self):
        self.assertEqual(self.check('0.10.0+6').returncode, 0)

    def test_used_or_lower_number_is_refused(self):
        for build in (6, 5):
            self.assert_refused('higher than 6', self.check(f'0.11.0+{build}'))
        # A fix for an old version can't take a number that a newer release has used.
        self.assert_refused('higher than 6', self.check('0.9.1+6'))

    def test_numbers_outside_the_limit_and_broken_versions_are_refused(self):
        for version in ('0.11.0+1000', '0.11.0+0', '0.11.0', '0.11+7', '0.11.0+07', '0.11.0-a_b+7', f'0.11.0-{"a" * 30}+7'):
            self.assert_refused('version', self.check(version))

    def test_other_tags_do_not_count(self):
        self.git('tag', 'v-experiment')
        self.assertEqual(self.check('0.11.0+7').returncode, 0)

    def test_a_checkout_without_tags_is_refused(self):
        self.git('tag', '-d', 'v0.9.0', 'v0.10.0')
        self.assert_refused('No earlier release tag', self.check('0.11.0+7'))


class ApksTest(Base):
    def setUp(self):
        super().setUp()
        self.version('1.2.3+7')
        self.sdk = make_sdk(self.root / 'sdk')
        self.dist = self.root / 'dist'
        self.dist.mkdir()
        make_release(self.dist)

    def check(self, signer=SIGNER):
        return self.run_script('apks', 'dist', ANDROID_HOME=self.sdk, ANDROID_SIGNING_CERT_SHA256=signer)

    def replace(self, suffix='-arm64-v8a', types=('arm64-v8a',), **facts):
        make_apk(self.dist / f'relay-v1.2.3-android{suffix}.apk', types, **facts)

    def test_complete_release_passes(self):
        done = self.check()
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_wrong_facts_are_refused(self):
        for reason, facts in (('build number', {'build': 2007}), ('version name', {'version': '1.2.4'}),
                              ('package name', {'package': 'dev.relay.app.taste'}), ('target SDK', {'target_sdk': 35}),
                              ('signer', {'signer': 'b' * 64}), ('processor types', {'types': TYPES}),
                              ('processor types', {'types': ('x86_64',)}), ('processor types', {'types': ()}),
                              ('librelay_bridge.so', {'libraries': ('libapp.so', 'libflutter.so')})):
            with self.subTest(reason, **facts):
                self.replace(**facts)
                self.assert_refused(reason, self.check())
        self.replace()
        self.replace('', TYPES[:2])
        self.assert_refused('processor types', self.check())

    def test_missing_extra_and_broken_files_are_refused(self):
        self.replace('-x86', ('x86',))
        self.assert_refused('exactly', self.check())
        (self.dist / 'relay-v1.2.3-android-x86.apk').unlink()
        (self.dist / 'relay-v1.2.3-android-x86_64.apk').write_text('no APK')
        self.assert_refused('x86_64', self.check())
        (self.dist / 'relay-v1.2.3-android-x86_64.apk').unlink()
        self.assert_refused('exactly', self.check())

    def test_missing_signer_setting_is_refused(self):
        self.assert_refused('signer', self.check(signer=''))


if __name__ == '__main__':
    unittest.main()
