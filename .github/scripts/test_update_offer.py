#!/usr/bin/env python3
"""Exercise the check of updates/android.json, the helper that writes it, and the Pages switch."""
import contextlib
import copy
import functools
import hashlib
import http.server
import io
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import threading
import unittest
from unittest import mock

from apk_test_support import SIGNER, make_apk, make_release, make_sdk
import update_offer

ROOT = Path(__file__).resolve().parents[2]
FIXTURES = Path(__file__).with_name('fixtures')
NONE = (FIXTURES / 'update-none.json').read_text()
OFFER = json.loads((FIXTURES / 'update-offer.json').read_text())


class Base(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.file = self.root / 'updates/android.json'
        self.file.parent.mkdir()
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.root)

    def write(self, content):
        if not isinstance(content, (str, bytes)):
            content = json.dumps(content)
        self.file.write_bytes(content if isinstance(content, bytes) else content.encode())

    def run_script(self, *args):
        """Reason of the refusal, or None."""
        with contextlib.redirect_stdout(io.StringIO()):
            try:
                update_offer.main(args)
            except update_offer.Refused as error:
                return str(error)
        return None

    def assert_passes(self, *args):
        self.assertIsNone(self.run_script(*args))

    def assert_refused(self, reason, *args):
        self.assertIn(reason, self.run_script(*args) or 'passed')


class FormatTest(Base):
    def test_committed_file_and_examples_pass(self):
        for text in ((ROOT / 'updates/android.json').read_bytes(), NONE, OFFER):
            self.write(text)
            self.assert_passes('check')

    def test_broken_files_are_refused(self):
        for content in ('', '[]', 'null', '{', '\ufeff' + NONE, b'\xff', '[' * 5000, NONE + ' ' * 16384,
                        '{"format": 1}', '{"offer": null}', '{"format": 2, "offer": null}', '{"format": true, "offer": null}',
                        '{"format": 1.0, "offer": null}', '{"format": 1, "offer": {}}', '{"format": 1, "offer": false}',
                        '{"format": 1, "offer": null, "more": 1}', '{"format": 1, "offer": {}, "offer": null}'):
            with self.subTest(content[:60]):
                self.write(content)
                self.assert_refused('updates/android.json', 'check')

    def check_changed(self, path, value):
        content = copy.deepcopy(OFFER)
        *parents, last = path
        functools.reduce(lambda part, key: part[key], parents, content['offer'])[last] = value
        self.write(content)
        return self.run_script('check')

    def test_limits(self):
        for path, value in ((['build'], 999), (['min_sdk'], 99), (['news'], []), (['news'], ['ü' * 120]),
                            (['files', 'x86_64', 'size'], 314572800)):
            with self.subTest(path, value=str(value)[:40]):
                self.assertIsNone(self.check_changed(path, value))

    def test_wrong_values_are_refused(self):
        x86 = ['files', 'x86_64']
        for path, value in (
                (['build'], 0), (['build'], 1000), (['build'], '7'), (['build'], True), (['build'], 7.0),
                (['min_sdk'], 23), (['min_sdk'], 100), (['version'], '1.2'), (['version'], '1.2.3-'),
                (['version'], '1.2.3/..'), (['version'], '1.2.3-' + 'a' * 27), (['version'], 1), (['more'], 1),
                (['news'], None), (['news'], 'text'), (['news'], ['a', 'b', 'c']), (['news'], ['']), (['news'], [' ']),
                (['news'], ['a' * 121]), (['news'], [1]), (['news'], ['a\nb']), (['news'], ['a\x7f']), (['news'], ['a\u202eb']),
                (['news'], ['a\u2069']), (['news'], ['\ud800']), (['news'], ['a\u2028b']),
                (['files'], []), (['files', 'x86'], {}), (x86, None), (x86 + ['more'], 1),
                (x86 + ['name'], '../relay-v1.2.3-android-x86_64.apk'), (x86 + ['name'], 'relay-v1.2.4-android-x86_64.apk'),
                (x86 + ['size'], 0), (x86 + ['size'], 314572801), (x86 + ['sha256'], 'A' * 64), (x86 + ['sha256'], 'a' * 63)):
            with self.subTest(path, value=str(value)[:40].encode('ascii', 'replace')):
                self.assertIn('updates/android.json', self.check_changed(path, value) or 'passed')

    def test_every_field_is_needed(self):
        for path in ([], ['files'], ['files', 'universal'], ['files', 'arm64-v8a']):
            for key in functools.reduce(lambda part, name: part[name], path, OFFER['offer']):
                content = copy.deepcopy(OFFER)
                del functools.reduce(lambda part, name: part[name], path, content['offer'])[key]
                with self.subTest(path, key=key):
                    self.write(content)
                    self.assert_refused('updates/android.json', 'check')


class ReleaseServer(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *args):
        pass


class ReleaseTest(Base):
    """A made-up release behind a local web server, and a repository with a main branch."""

    def setUp(self):
        super().setUp()
        self.web = self.root / 'web'
        server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), functools.partial(ReleaseServer, directory=self.web))
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        address = f'http://127.0.0.1:{server.server_port}'
        settings = {'ANDROID_HOME': make_sdk(self.root / 'sdk'), 'ANDROID_SIGNING_CERT_SHA256': SIGNER}
        for patch in (mock.patch.multiple(update_offer, DOWNLOADS=f'{address}/files', RELEASES=f'{address}/api'),
                      mock.patch.dict(os.environ, settings)):
            patch.start()
            self.addCleanup(patch.stop)
        self.publish('1.2.3', 7)
        self.git('init', '-q', '-b', 'main')
        self.write(NONE)
        self.commit()

    def git(self, *args):
        subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'commit.gpgsign=false', *args],
                       check=True, capture_output=True)

    def commit(self):
        self.git('add', 'updates')
        self.git('commit', '-qm', 'offer')
        self.git('update-ref', 'refs/remotes/origin/main', 'HEAD')

    def publish(self, version, build):
        folder = self.web / f'files/v{version}'
        folder.mkdir(parents=True)
        make_release(folder, version, build=build)
        self.describe(version)

    def describe(self, version, **changes):
        """What GitHub says about the release."""
        assets = [{'name': path.name, 'size': path.stat().st_size, 'state': 'uploaded'}
                  for path in (self.web / f'files/v{version}').iterdir()]
        (self.web / 'api').mkdir(exist_ok=True)
        (self.web / f'api/v{version}').write_text(json.dumps({'draft': False, 'assets': assets} | changes))

    def offer(self, *news, version='1.2.3'):
        self.assert_passes('write', version, *(part for line in news for part in ('--news', line)))
        return json.loads(self.file.read_text())

    def test_helper_writes_an_offer_that_passes(self):
        offer = self.offer('One – line', 'Two')['offer']
        self.assertEqual((offer['version'], offer['build'], offer['min_sdk'], offer['news']), ('1.2.3', 7, 24, ['One – line', 'Two']))
        apk = (self.web / 'files/v1.2.3/relay-v1.2.3-android-x86_64.apk').read_bytes()
        self.assertEqual(offer['files']['x86_64'], {'name': 'relay-v1.2.3-android-x86_64.apk', 'size': len(apk),
                                                    'sha256': hashlib.sha256(apk).hexdigest()})
        self.assert_passes('check', '--release')
        self.assert_passes('check', '--base', 'main')

    def test_helper_leaves_the_file_alone_when_something_is_wrong(self):
        self.assert_refused('not published', 'write', '1.2.4')
        self.assert_refused('120', 'write', '1.2.3', '--news', 'a' * 121)
        self.assertEqual(self.file.read_text(), NONE)

    def test_offer_must_match_the_release(self):
        good = self.offer()
        for reason, path, value in (('build number', ['build'], 8), ('min_sdk', ['min_sdk'], 25),
                                    ('size', ['files', 'universal', 'size'], 5),
                                    ('SHA-256', ['files', 'arm64-v8a', 'sha256'], 'b' * 64)):
            content = copy.deepcopy(good)
            *parents, last = path
            functools.reduce(lambda part, key: part[key], parents, content['offer'])[last] = value
            with self.subTest(reason):
                self.write(content)
                self.assert_refused(reason, 'check', '--release')
                self.assert_refused(reason, 'check', '--base', 'main')

    def test_wrong_apks_in_the_release_are_refused(self):
        apk = self.web / 'files/v1.2.3/relay-v1.2.3-android-x86_64.apk'
        for reason, types, facts in (('signer', ('x86_64',), {'signer': 'b' * 64}), ('processor types', ('arm64-v8a',), {}),
                                     ('build number', ('x86_64',), {'build': 4007})):
            make_apk(apk, types, **({'build': 7} | facts))
            self.describe('1.2.3')
            with self.subTest(reason):
                self.assert_refused(reason, 'write', '1.2.3')
        apk.unlink()
        self.describe('1.2.3')
        self.assert_refused('has no file', 'write', '1.2.3')

    def test_unpublished_release_is_refused(self):
        self.offer()
        self.describe('1.2.3', draft=True)
        self.assert_refused('not published', 'check', '--release')
        (self.web / 'api/v1.2.3').unlink()
        self.assert_refused('not published', 'check', '--release')

    def test_only_a_changed_offer_needs_the_release(self):
        self.offer()
        self.commit()
        (self.web / 'api/v1.2.3').unlink()
        self.assert_passes('check', '--base', 'main')
        self.assert_passes('withdraw')
        self.assert_passes('check', '--base', 'main')
        self.assertEqual(self.file.read_text(), NONE)

    def test_lower_build_than_ever_offered_is_refused(self):
        self.publish('1.3.0', 8)
        self.offer(version='1.3.0')
        self.commit()
        self.assert_refused('lower', 'write', '1.2.3')
        self.run_script('withdraw')
        self.commit()
        self.assert_refused('lower', 'write', '1.2.3')
        self.offer('Offered again', version='1.3.0')
        self.assert_passes('check', '--base', 'main')

    def test_lower_build_merged_after_a_higher_one_is_refused_on_main(self):
        self.publish('1.3.0', 8)
        lower = self.offer()
        higher = self.offer(version='1.3.0')
        self.commit()
        self.assert_passes('check', '--base', 'HEAD')
        self.write(lower)
        self.commit()
        self.assert_refused('lower', 'check', '--base', 'HEAD')
        self.write(higher)
        self.commit()
        self.assert_passes('check', '--base', 'HEAD')

    def test_files_of_an_offered_build_never_change(self):
        self.offer()
        self.commit()
        make_apk(self.web / 'files/v1.2.3/relay-v1.2.3-android-x86_64.apk', ('x86_64',), libraries=(
            'libapp.so', 'libflutter.so', 'librelay_bridge.so', 'libnew.so'))
        self.describe('1.2.3')
        self.assert_refused('other files', 'write', '1.2.3')


class PagesTest(Base):
    def test_pages_checks_the_history_and_publishes_only_a_fresh_folder(self):
        workflow = (ROOT / '.github/workflows/update-pages.yml').read_text()
        self.assertIn('fetch-depth: 0', workflow)
        self.assertIn('update_offer.py check --base HEAD\n', workflow)
        self.assertIn('path: ${{ runner.temp }}/site\n', workflow)

    def state(self, status, offer=NONE, body='{"build_type": "workflow"}'):
        workflow = (ROOT / '.github/workflows/update-pages.yml').read_text()
        script = textwrap.dedent(workflow.split('id: pages\n', 1)[1].split('run: |\n', 1)[1].split('      - name:', 1)[0])
        self.write(offer)
        curl = self.root / 'curl'
        curl.write_text(f"#!/bin/sh\nprintf '%s' '{body}' > \"$RUNNER_TEMP/pages.json\"\nprintf {status}\n")
        curl.chmod(0o755)
        output = self.root / 'output'
        output.write_text('')
        env = os.environ | {'PATH': f'{self.root}:{os.environ["PATH"]}', 'RUNNER_TEMP': str(self.root), 'REPO': 'o/r',
                            'GH_TOKEN': 'none', 'GITHUB_OUTPUT': str(output), 'GITHUB_STEP_SUMMARY': os.devnull}
        done = subprocess.run(['bash', '-e', '-c', script], env=env, capture_output=True, text=True)
        return done.returncode, output.read_text().strip()

    def test_pages_on_publishes(self):
        self.assertEqual(self.state(200), (0, 'publish=true'))

    def test_pages_off_is_only_fine_without_an_offer(self):
        self.assertEqual(self.state(404), (0, 'publish=false'))
        self.assertEqual(self.state(404, OFFER), (1, ''))

    def test_wrong_source_and_other_answers_fail(self):
        self.assertEqual(self.state(200, body='{"build_type": "legacy"}'), (1, ''))
        for status in (403, 500):
            self.assertEqual(self.state(status), (1, ''))


if __name__ == '__main__':
    unittest.main()
