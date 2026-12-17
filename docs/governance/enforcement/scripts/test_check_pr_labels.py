import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_pr_labels.py')
_SPEC = importlib.util.spec_from_file_location('check_pr_labels', SCRIPT)
labels_mod = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(labels_mod)

COMPAT_BODY = '## Compatibility\n\nCompatibility: older clients ignore the new optional field (PRO-014).\n'


def check(name_status: str, labels=(), body: str = ''):
    return labels_mod.check(labels_mod.parse_name_status(name_status), list(labels), body)


class PrLabelCoreTests(unittest.TestCase):
    def test_unrelated_change_without_labels_passes(self):
        self.assertEqual(check('M\tREADME.md\nA\tapps/mobile/lib/features/chat/x.dart\n'), [])

    def test_relay_protocol_crate_change_requires_compat(self):
        errors = check('M\tcrates/relay-protocol/src/http.rs\n')
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0].startswith('WF-010: missing `compat` label'), errors)
        self.assertIn('crates/relay-protocol/src/http.rs', errors[0])
        self.assertEqual(check('M\tcrates/relay-protocol/src/http.rs\n', ['compat']), [])

    def test_protocol_prose_does_not_require_compat(self):
        self.assertEqual(check('M\tdocs/protocol/README.md\nM\tdocs/protocol/http-errors.md\n'), [])

    def test_added_fixture_requires_compat_label_but_not_notes(self):
        errors = check('A\tdocs/protocol/fixtures/ws/new_frame.json\n')
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0].startswith('WF-010: missing `compat` label'), errors)
        self.assertEqual(check('A\tdocs/protocol/fixtures/ws/new_frame.json\n', ['compat']), [])

    def test_edited_fixture_requires_compat_label_and_notes(self):
        errors = check('M\tdocs/protocol/fixtures/message_send.json\n')
        self.assertEqual([e.split(':', 1)[0] for e in errors], ['WF-010', 'PRO-005', 'PRO-005'])
        self.assertIn('missing `compat` label', errors[1])
        self.assertIn('backward-compatibility impact', errors[2])

        errors = check('M\tdocs/protocol/fixtures/message_send.json\n', ['compat'])
        self.assertEqual(len(errors), 1)
        self.assertTrue(errors[0].startswith('PRO-005: PR body must document'), errors)

        self.assertEqual(check('M\tdocs/protocol/fixtures/message_send.json\n', ['compat'], COMPAT_BODY), [])

    def test_deleted_fixture_requires_compat_label_and_notes(self):
        errors = check('D\tdocs/protocol/fixtures/ws/auth_refresh.json\n', ['compat'])
        self.assertEqual(len(errors), 1)
        self.assertIn('PRO-005', errors[0])
        self.assertIn('docs/protocol/fixtures/ws/auth_refresh.json', errors[0])
        self.assertEqual(check('D\tdocs/protocol/fixtures/ws/auth_refresh.json\n', ['compat'], COMPAT_BODY), [])

    def test_renamed_fixture_counts_as_removal_of_old_path(self):
        diff = 'R100\tdocs/protocol/fixtures/message_send.json\tdocs/protocol/fixtures/ws/message_send.json\n'
        errors = check(diff, ['compat'])
        self.assertEqual(len(errors), 1)
        self.assertIn('PRO-005', errors[0])
        self.assertIn('docs/protocol/fixtures/message_send.json', errors[0])

    def test_rename_into_guarded_path_requires_label(self):
        errors = check('R095\tscratch/0003_new.sql\tserver/relay-server/migrations/0005_new.sql\n')
        self.assertEqual(len(errors), 1)
        self.assertIn('`migration`', errors[0])
        self.assertIn('server/relay-server/migrations/0005_new.sql', errors[0])

    def test_rename_out_of_guarded_path_requires_label(self):
        errors = check('R100\tcrates/relay-core/src/account/session.rs\tcrates/relay-core/src/session.rs\n')
        self.assertEqual(len(errors), 1)
        self.assertIn('`security`', errors[0])

    def test_copied_fixture_is_an_addition(self):
        diff = 'C100\tdocs/protocol/fixtures/message_send.json\tdocs/protocol/fixtures/message_send_v2.json\n'
        self.assertEqual(check(diff, ['compat']), [])

    def test_postgres_and_sqlite_migrations_require_migration_label(self):
        for path in ('server/relay-server/migrations/0005_x.sql', 'crates/relay-storage/migrations/0003_x.sql'):
            with self.subTest(path=path):
                errors = check(f'A\t{path}\n')
                self.assertEqual(len(errors), 1)
                self.assertTrue(errors[0].startswith('WF-010: missing `migration` label'), errors)
                self.assertEqual(check(f'M\t{path}\n', ['migration']), [])

    def test_security_paths_require_security_label(self):
        paths = (
            'server/relay-server/src/modules/auth/tokens.rs',
            'server/relay-server/src/infrastructure/postgres/auth.rs',
            'server/relay-server/src/transport/http/bearer.rs',
            'server/relay-server/src/transport/ws/authentication.rs',
            'server/relay-server/src/transport/ws/connection.rs',
            'server/relay-server/src/config/mod.rs',
            'crates/relay-core/src/account/session.rs',
            'crates/relay-bridge/src/api/account.rs',
            'crates/relay-crypto/src/lib.rs',
            'apps/mobile/lib/features/auth/data/auth_repository.dart',
            'apps/mobile/lib/services/secure_storage/session_store.dart',
            'apps/cli/src/session.rs',
            'deny.toml',
            'docs/governance/enforcement/scripts/check_secrets.py',
            '.github/workflows/audit.yml',
        )
        for path in paths:
            with self.subTest(path=path):
                errors = check(f'M\t{path}\n')
                self.assertEqual(len(errors), 1, errors)
                self.assertTrue(errors[0].startswith('WF-010: missing `security` label'), errors)
                self.assertEqual(check(f'M\t{path}\n', ['security']), [])

    def test_exact_file_patterns_do_not_match_prefixes(self):
        self.assertEqual(check('M\tdocs/deny.toml.md\nM\tserver/relay-server/src/transport/http/bearer_test.rs\n'), [])

    def test_multiple_label_classes_reported_together(self):
        diff = ('M\tcrates/relay-protocol/src/lib.rs\n'
                'A\tserver/relay-server/migrations/0005_x.sql\n'
                'M\tserver/relay-server/src/modules/auth/service.rs\n')
        errors = check(diff, ['migration'])
        self.assertEqual(len(errors), 2)
        self.assertIn('`compat`', errors[0])
        self.assertIn('`security`', errors[1])
        self.assertEqual(check(diff, ['compat', 'migration', 'security']), [])

    def test_labels_match_case_insensitively(self):
        diff = 'M\tdocs/protocol/fixtures/message_send.json\nA\tcrates/relay-storage/migrations/0003_x.sql\n'
        self.assertEqual(check(diff, ['Compat', ' MIGRATION '], COMPAT_BODY), [])

    def test_compat_notes_conventions(self):
        accepted = (
            'Compatibility: deployed clients ignore the added field.',
            '- **Compatibility:** old clients keep working.',
            '### Compatibility impact\n\nVersion-1 clients decode the frame unchanged.\n',
            '## Backward compatibility\n- Server must deploy first.\n',
        )
        for body in accepted:
            with self.subTest(body=body):
                self.assertTrue(labels_mod.has_compat_notes(body))
        rejected = (
            '',
            'Compatibility:',
            'Compatibility: N/A',
            '- Compatibility: TBD',
            '## Compatibility\n\n<!-- describe impact -->\n- Compatibility:\n\n## Gate impact\n- Target gate: G2\n',
            '<!-- Compatibility: hidden in a comment -->',
            '## Summary\nNo compat notes here.\n',
            '## Compatibility\n---\n',
            '## Compatibility\n  - - -  \n\n## Gate impact\n- Target gate: G2\n',
            '## Compatibility\n***\n',
            '## Compatibility\n* * *\n',
            '## Compatibility\n___\n',
            '## Compatibility\n_ _ _\n',
            'Compatibility: ---\n',
        )
        for body in rejected:
            with self.subTest(body=body):
                self.assertFalse(labels_mod.has_compat_notes(body))

        self.assertTrue(labels_mod.has_compat_notes(
            '## Compatibility\n---\n\nOlder clients ignore the added optional field.\n'
        ))

    def test_unedited_pr_template_has_no_compat_notes(self):
        template = Path(__file__).resolve().parents[4] / '.github' / 'pull_request_template.md'
        if not template.is_file():
            self.skipTest('PR template not installed')
        self.assertFalse(labels_mod.has_compat_notes(template.read_text(encoding='utf-8')))

    def test_parse_name_status_rejects_garbage(self):
        with self.assertRaises(ValueError):
            labels_mod.parse_name_status('garbage-without-tab\n')


class PrLabelCliTests(unittest.TestCase):
    def run_checker(self, name_status: str, labels=None, body: str = '', extra=(), cwd=None):
        env = {k: v for k, v in os.environ.items() if k not in ('PR_LABELS', 'PR_BODY')}
        if labels is not None:
            env['PR_LABELS'] = json.dumps(labels)
        env['PR_BODY'] = body
        return subprocess.run(
            [sys.executable, str(SCRIPT), '--name-status-file', '-', *extra],
            input=name_status,
            cwd=cwd,
            env=env,
            capture_output=True,
            text=True,
        )

    def test_cli_fails_with_rule_prefixed_lines(self):
        res = self.run_checker('A\tserver/relay-server/migrations/0005_x.sql\n', labels=[])
        self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
        self.assertIn('WF-010: missing `migration` label', res.stdout)

    def test_cli_passes_with_labels_and_body_from_env(self):
        res = self.run_checker('M\tdocs/protocol/fixtures/message_send.json\n', labels=['compat'], body=COMPAT_BODY)
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertIn('PR labels OK', res.stdout)

    def test_cli_rule_filter_limits_checks(self):
        diff = 'M\tdocs/protocol/fixtures/message_send.json\n'
        res = self.run_checker(diff, labels=['compat'], extra=('--rule', 'WF-010'))
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        res = self.run_checker(diff, labels=['compat'], extra=('--rule', 'PRO-005'))
        self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
        self.assertTrue(res.stdout.startswith('PRO-005:'), res.stdout)

    def test_cli_rejects_invalid_labels_json(self):
        env = {k: v for k, v in os.environ.items() if k != 'PR_LABELS'}
        env['PR_LABELS'] = '{not json'
        res = subprocess.run(
            [sys.executable, str(SCRIPT), '--name-status-file', '-'],
            input='M\tREADME.md\n', env=env, capture_output=True, text=True,
        )
        self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
        self.assertIn('invalid labels JSON', res.stdout)

    def test_cli_body_file_and_label_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            body = Path(tmp) / 'body.md'
            body.write_text(COMPAT_BODY, encoding='utf-8')
            res = self.run_checker(
                'D\tdocs/protocol/fixtures/ws/auth_refresh.json\n',
                extra=('--label', 'COMPAT', '--body-file', str(body)),
            )
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_cli_base_ref_diffs_git_history(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def git(*args):
                return subprocess.run(['git', '-C', str(root), *args], check=True, capture_output=True, text=True)

            git('init', '-b', 'main')
            git('config', 'user.email', 'test@example.com')
            git('config', 'user.name', 'Test')
            fixtures = root / 'docs' / 'protocol' / 'fixtures'
            fixtures.mkdir(parents=True)
            (fixtures / 'message_send.json').write_text('{"type": "message.send", "v": 1}\n', encoding='utf-8')
            git('add', '.')
            git('commit', '-m', 'docs(protocol): baseline (PRO-005)')
            git('checkout', '-b', 'feat/x')
            git('mv', 'docs/protocol/fixtures/message_send.json', 'docs/protocol/fixtures/send.json')
            git('commit', '-m', 'docs(protocol): rename fixture (PRO-005)')

            env ={k: v for k, v in os.environ.items() if k not in ('PR_LABELS', 'PR_BODY')}
            res = subprocess.run(
                [sys.executable, str(SCRIPT), '--base-ref', 'main', '--root', str(root), '--label', 'compat'],
                env=env, capture_output=True, text=True,
            )
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertIn('PRO-005: PR body must document', res.stdout)
            self.assertIn('docs/protocol/fixtures/message_send.json', res.stdout)

    def test_cli_base_ref_handles_quoted_and_special_character_fixture_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def git(*args):
                return subprocess.run(['git', '-C', str(root), *args], check=True, capture_output=True, text=True)

            git('init', '-b', 'main')
            git('config', 'user.email', 'test@example.com')
            git('config', 'user.name', 'Test')
            fixtures = root / 'docs' / 'protocol' / 'fixtures'
            fixtures.mkdir(parents=True)
            quoted_old = 'a"b\tc.json'
            quoted_new = 'a"b\td.json'
            utf8_name = 'café.json'
            (fixtures / quoted_old).write_text('{"v": 1}\n', encoding='utf-8')
            (fixtures / utf8_name).write_text('{"v": 1}\n', encoding='utf-8')
            git('add', '.')
            git('commit', '-m', 'docs(protocol): baseline (PRO-005)')
            git('checkout', '-b', 'feat/quoted')
            git('mv', f'docs/protocol/fixtures/{quoted_old}', f'docs/protocol/fixtures/{quoted_new}')
            git('commit', '-m', 'docs(protocol): rename quoted fixture (PRO-005)')

            env = {k: v for k, v in os.environ.items() if k not in ('PR_LABELS', 'PR_BODY')}
            wf_res = subprocess.run(
                [sys.executable, str(SCRIPT), '--base-ref', 'main', '--root', str(root), '--rule', 'WF-010'],
                env=env, capture_output=True, text=True,
            )
            self.assertEqual(wf_res.returncode, 1, wf_res.stdout + wf_res.stderr)
            self.assertIn('WF-010: missing `compat` label', wf_res.stdout)

            pro_res = subprocess.run(
                [sys.executable, str(SCRIPT), '--base-ref', 'main', '--root', str(root), '--rule', 'PRO-005',
                 '--label', 'compat'],
                env=env, capture_output=True, text=True,
            )
            self.assertEqual(pro_res.returncode, 1, pro_res.stdout + pro_res.stderr)
            self.assertIn('PRO-005: PR body must document', pro_res.stdout)
            self.assertIn(f'docs/protocol/fixtures/{quoted_old}', pro_res.stdout)

            (fixtures / utf8_name).write_text('{"v": 2}\n', encoding='utf-8')
            git('add', '.')
            git('commit', '-m', 'docs(protocol): edit utf8 fixture (PRO-005)')
            pro_utf8 = subprocess.run(
                [sys.executable, str(SCRIPT), '--base-ref', 'main', '--root', str(root), '--rule', 'PRO-005',
                 '--label', 'compat'],
                env=env, capture_output=True, text=True,
            )
            self.assertEqual(pro_utf8.returncode, 1, pro_utf8.stdout + pro_utf8.stderr)
            self.assertIn(f'docs/protocol/fixtures/{utf8_name}', pro_utf8.stdout)

            ok_res = subprocess.run(
                [sys.executable, str(SCRIPT), '--base-ref', 'main', '--root', str(root),
                 '--label', 'compat'],
                env=dict(env, PR_BODY=COMPAT_BODY), capture_output=True, text=True,
            )
            self.assertEqual(ok_res.returncode, 0, ok_res.stdout + ok_res.stderr)

    def test_parse_name_status_nul_delimited_renames_and_edits(self):
        nul_text = (
            'R100\x00docs/protocol/fixtures/a"b\tc.json\x00docs/protocol/fixtures/a"b\td.json\x00'
            'M\x00docs/protocol/fixtures/café.json\x00'
        )
        changes = labels_mod.parse_name_status(nul_text)
        self.assertEqual(len(changes), 2)
        self.assertEqual(changes[0].status, 'R')
        self.assertEqual(changes[0].old_path, 'docs/protocol/fixtures/a"b\tc.json')
        self.assertEqual(changes[0].path, 'docs/protocol/fixtures/a"b\td.json')
        self.assertEqual(changes[1].status, 'M')
        self.assertEqual(changes[1].path, 'docs/protocol/fixtures/café.json')


if __name__ == '__main__':
    unittest.main()
