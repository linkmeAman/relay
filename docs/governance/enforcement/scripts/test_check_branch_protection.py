import copy
import json
import os
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

from check_branch_protection import WORKFLOWS, check_live, check_static, parse_workflow
from conformance_report import ci_token_exists, collect_ci_evidence, evaluate_rules, parse_rules

SCRIPT = Path(__file__).with_name('check_branch_protection.py')
ROOT = Path(__file__).resolve().parents[4]
POLICY = json.loads((SCRIPT.parent.parent / 'branch-protection.json').read_text())
WORKFLOW = '''on:
  pull_request:
  push:
    paths: ['mobile/**']
jobs:
  changes:
    name: Detect changes
  shard:
    name: Tests (${{ matrix.shard }})
    needs: changes
    strategy:
      matrix:
        shard: [1, 2]
  gate:
    name: 'Tests gate' # display name
    needs:
      - changes
      - shard
    if: always()
'''


class BranchProtectionTests(unittest.TestCase):
    def setUp(self):
        self.policy = dict(POLICY, required_contexts=['Tests gate'])
        self.protection = {
            'required_pull_request_reviews': {'required_approving_review_count': 1},
            'enforce_admins': {'enabled': True},
            'required_linear_history': {'enabled': True},
            'allow_force_pushes': {'enabled': False},
            'allow_deletions': {'enabled': False},
            'required_status_checks': {'contexts': ['Tests gate']},
        }
        self.repository = {'allow_squash_merge': True, 'allow_merge_commit': False, 'allow_rebase_merge': False}

    def test_parsing_and_shard_aggregation(self):
        jobs = parse_workflow(WORKFLOW)
        self.assertEqual(jobs['gate']['name'], 'Tests gate')
        self.assertEqual(jobs['gate']['needs'], ['changes', 'shard'])
        self.assertTrue(jobs['shard']['matrix'])
        self.assertEqual(check_static(self.policy, {'ci.yml': WORKFLOW}), [])
        inline = WORKFLOW.replace('needs:\n      - changes\n      - shard', 'needs: [changes, shard]')
        self.assertEqual(parse_workflow(inline), jobs)

    def test_missing_context(self):
        errors = check_static(dict(self.policy, required_contexts=[]), {'ci.yml': WORKFLOW})
        self.assertEqual(errors, ['WF-011: PR gate missing from manifest: Tests gate'])

    def test_renamed_job(self):
        errors = check_static(self.policy, {'ci.yml': WORKFLOW.replace("'Tests gate'", 'Renamed gate')})
        self.assertEqual(len(errors), 2)
        self.assertIn('WF-011: manifest context has no PR gate: Tests gate', errors)
        self.assertIn('WF-011: PR gate missing from manifest: Renamed gate', errors)

    def test_new_job(self):
        errors = check_static(self.policy, {'ci.yml': WORKFLOW + '  new:\n    name: New gate\n'})
        self.assertEqual(errors, ['WF-011: PR gate missing from manifest: New gate'])

    def test_requires_unfiltered_pr_trigger(self):
        for source in (WORKFLOW.replace('  pull_request:\n', ''),
                       WORKFLOW.replace('  pull_request:', "  pull_request:\n    paths: ['src/**']"),
                       'on: [pull_request]\njobs: {}'):
            with self.subTest(source=source), self.assertRaises(ValueError):
                parse_workflow(source)

    def test_unaggregated_matrix_or_missing_name(self):
        for addition in ('  extra:\n    strategy:\n      matrix:\n        shard: [1, 2]\n',
                         '  extra:\n    name: Tests (${{ matrix.shard }})\n'):
            errors = check_static(self.policy, {'ci.yml': WORKFLOW + addition})
            self.assertTrue(any('stable display name' in error for error in errors))

    def test_live_json_passes(self):
        self.assertEqual(check_live(self.policy, self.protection, self.repository), [])

    def test_live_checks_array(self):
        self.protection['required_status_checks'] = {'checks': [{'context': 'Tests gate', 'app_id': 1}]}
        self.assertEqual(check_live(self.policy, self.protection, self.repository), [])

    def test_live_merge_settings_fail(self):
        for field, value in (('allow_merge_commit', True), ('allow_rebase_merge', True), ('allow_squash_merge', False)):
            with self.subTest(field=field):
                errors = check_live(self.policy, self.protection, dict(self.repository, **{field: value}))
                self.assertEqual(len(errors), 1)
                self.assertTrue(errors[0].startswith(f'WF-003: {field}'))

    def test_live_protection_flags_fail(self):
        for field, rule in (('enforce_admins', 'WF-002'), ('required_linear_history', 'WF-003'),
                            ('allow_force_pushes', 'WF-002'), ('allow_deletions', 'WF-002')):
            with self.subTest(field=field):
                protection = copy.deepcopy(self.protection)
                protection[field]['enabled'] = not protection[field]['enabled']
                errors = check_live(self.policy, protection, self.repository)
                self.assertEqual(len(errors), 1)
                self.assertTrue(errors[0].startswith(f'{rule}: {field}'))

    def test_live_context_missing(self):
        self.protection['required_status_checks'] = None
        self.assertEqual(check_live(self.policy, self.protection, self.repository),
                         ['WF-011: context is not required: Tests gate'])

    def test_live_protection_or_pr_requirement_missing(self):
        for protection in (None, {'message': 'Not Found'}, dict(self.protection, required_pull_request_reviews=None)):
            with self.subTest(protection=protection):
                self.assertTrue(any(e.startswith('WF-002:') for e in check_live(self.policy, protection, self.repository)))

    def test_live_approval_count_requires_integer_at_least_one(self):
        for bad in ({}, {'required_approving_review_count': 0}, {'required_approving_review_count': -1},
                    {'required_approving_review_count': True}, {'required_approving_review_count': False},
                    {'required_approving_review_count': '1'}, {'required_approving_review_count': None}):
            with self.subTest(reviews=bad):
                protection = dict(self.protection, required_pull_request_reviews=bad)
                errors = check_live(self.policy, protection, self.repository)
                self.assertTrue(any(e.startswith('WF-002:') for e in errors), errors)
        ok_protection = dict(self.protection, required_pull_request_reviews={'required_approving_review_count': 1})
        self.assertEqual(check_live(self.policy, ok_protection, self.repository), [])

    def test_inline_strategy_rejected(self):
        for addition in (
            '  extra:\n    name: Inline matrix\n    strategy: { matrix: { shard: [1, 2] } }\n',
            '  extra:\n    name: Inline matrix\n    strategy:\n      { matrix: { shard: [1, 2] } }\n',
        ):
            with self.subTest(addition=addition):
                source = WORKFLOW + addition
                with self.assertRaises(ValueError):
                    parse_workflow(source)
                with self.assertRaises(ValueError):
                    check_static(self.policy, {'ci.yml': source})

    def test_cli_files_and_stdin(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, value in (('policy', self.policy), ('protection', self.protection), ('repo', self.repository)):
                (root / name).write_text(json.dumps(value))
            command = [sys.executable, str(SCRIPT), '--manifest', str(root / 'policy'), '--live',
                       '--protection', str(root / 'protection'), '--repository', str(root / 'repo')]
            result = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            command[-3] = '-'
            result = subprocess.run(command, input=json.dumps(self.protection), capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            result = subprocess.run(command, input='{bad', capture_output=True, text=True)
            self.assertEqual(result.returncode, 1)
            self.assertIn('WF-011: branch-protection input error:', result.stdout)

    def test_real_workflows_and_conformance_detection(self):
        result = subprocess.run([sys.executable, str(SCRIPT), '--root', str(ROOT)], capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        exact, lines, _, _ = collect_ci_evidence(ROOT)
        self.assertTrue(ci_token_exists('branch-protection', exact, lines))
        rules = [r for r in parse_rules(ROOT / 'docs/governance') if r.rule_id in ('WF-002', 'WF-003', 'WF-011')]
        self.assertEqual(len(rules), 3)
        self.assertTrue(all(r['status'] == 'ENFORCED' for r in evaluate_rules(rules, ROOT)))

    def test_ci_event_routing(self):
        source = (ROOT / '.github/workflows/governance.yml').read_text()
        self.assertIn("\n  schedule:\n    - cron:", source)
        self.assertNotIn('pull_request_target', source)
        job, checkout, manifest, notice, live = source.split('\n  branch-protection:\n')[1].split('\n      - name: ')
        self.assertEqual(job, '    name: Branch protection\n    runs-on: ubuntu-latest\n    steps:')
        self.assertIn('persist-credentials: false', checkout)
        self.assertEqual(manifest.strip(), 'Check branch-protection gate manifest (WF-011)\n'
                         '        run: python3 docs/governance/enforcement/scripts/check_branch_protection.py')
        # Bind conditions to the actual steps; unrelated matching text cannot satisfy this test.
        self.assertEqual(notice.splitlines()[1], "        if: github.event_name != 'schedule'")
        self.assertEqual(live.splitlines()[1], "        if: github.event_name == 'schedule'")
        self.assertIn('GH_TOKEN: ${{ secrets.BRANCH_PROTECTION_TOKEN }}', live)
        self.assertNotIn('continue-on-error:', live)
        self.assertEqual(source.count('secrets.BRANCH_PROTECTION_TOKEN'), 1)
        self.assertNotIn('env:', notice)
        warning_shell = notice.split('        run: ', 1)[1].strip()
        for event, head in (('pull_request', 'owner/repo'), ('pull_request', 'fork/repo'),
                            ('push', ''), ('workflow_call', '')):
            for token in ('', 'secret-live-token-sentinel'):
                with self.subTest(event=event, head=head, token_present=bool(token)):
                    result = subprocess.run(
                        ['bash', '-e', '-c', 'gh() { exit 99; }\n' + warning_shell],
                        capture_output=True, text=True,
                        env=dict(os.environ, EVENT_NAME=event, PR_HEAD_REPO=head, GH_TOKEN=token),
                    )
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertIn('::warning::Live branch protection is not checked', result.stdout)
                    self.assertIn('docs/governance/enforcement/branch-protection.md', result.stdout)
                    self.assertNotIn('secret-live-token-sentinel', result.stdout + result.stderr)

    def test_ci_scheduled_live_audit_and_api_failures(self):
        for rel in ('.github/workflows/governance.yml', 'docs/governance/enforcement/.github/workflows/governance.yml'):
            source = (ROOT / rel).read_text()
            shell = textwrap.dedent(source.rsplit('        run: |\n', 1)[1])
            self.assertIn("if: github.event_name != 'schedule'", source)
            self.assertIn("if: github.event_name == 'schedule'", source)
            self.assertIn('::warning::Live branch protection is not checked', source)
            self.assertEqual(source, (ROOT / '.github/workflows/governance.yml').read_text())
            secret_sentinel = 'secret-live-token-sentinel'
            cases = [
                ('', 'schedule', '', 'gh() { return 99; }', '::error::WF-002:', 1),
                (secret_sentinel, 'schedule', '', 'gh() { printf "%s" "$2" >/dev/null; }', 'branch protection live JSON OK', 1),
                (secret_sentinel, 'schedule', '', 'invalid-live', 'WF-002: required_approving_review_count', 1),
                (secret_sentinel, 'schedule', '', 'gh() { return 1; }', '::error::WF-002:', 1),
                (secret_sentinel, 'schedule', '', 'gh() { [[ "$2" == */protection ]]; }', '::error::WF-003:', 1),
            ]
            with tempfile.TemporaryDirectory() as tmp:
                for token, event_name, head_repo, stub, message, code in cases:
                    with self.subTest(workflow=rel, event=event_name, head_repo=head_repo, message=message):
                        env = {
                            'GH_TOKEN': token, 'REPO': 'owner/repo', 'EVENT_NAME': event_name,
                            'PR_HEAD_REPO': head_repo, 'RUNNER_TEMP': tmp, 'PATH': os.environ['PATH'],
                        }
                        if message in ('branch protection live JSON OK', 'WF-002: required_approving_review_count'):
                            # Provide valid protection/repository JSON via stubbed gh + real manifest in ROOT
                            stub = (
                                f'gh() {{ if [[ "$2" == */protection ]]; then cat "{tmp}/p.json"; '
                                f'else cat "{tmp}/r.json"; fi; }}'
                            )
                            valid_p = dict(self.protection, required_pull_request_reviews={'required_approving_review_count': 1})
                            valid_p['required_status_checks'] = {'contexts': POLICY['required_contexts']}
                            (Path(tmp) / 'p.json').write_text(json.dumps(valid_p))
                            (Path(tmp) / 'r.json').write_text(json.dumps(self.repository))
                            if message == 'branch protection live JSON OK':
                                code = 0
                            else:
                                valid_p['required_pull_request_reviews'] = {'required_approving_review_count': 0}
                                (Path(tmp) / 'p.json').write_text(json.dumps(valid_p))
                        result = subprocess.run(
                            ['bash', '-c', stub + '\n' + shell],
                            cwd=ROOT, capture_output=True, text=True, env=env,
                        )
                        self.assertEqual(result.returncode, code, result.stdout + result.stderr)
                        self.assertIn(message, result.stdout)
                        self.assertNotIn(secret_sentinel, result.stdout + result.stderr)

    def test_conformance_job_is_blocking_and_preserves_artifact(self):
        for rel in ('.github/workflows/governance.yml', 'docs/governance/enforcement/.github/workflows/governance.yml'):
            with self.subTest(workflow=rel):
                text = (ROOT / rel).read_text(encoding='utf-8')
                section = text.split('\n  conformance:\n', 1)[1].split('\n  branch-protection:\n', 1)[0]
                self.assertNotIn('continue-on-error: true', section)
                upload_part = section.split('Upload conformance report', 1)[1]
                self.assertIn('if: always()', upload_part)
        # Injected report-generation failure fails non-zero when run via the workflow command.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            gov = root / 'docs' / 'governance'
            gov.mkdir(parents=True)
            (gov / '01_decision_governance.md').write_bytes(b'\xff\xfe')
            out = gov / 'CONFORMANCE.md'
            res = subprocess.run(
                [sys.executable, str(ROOT / 'docs/governance/enforcement/scripts/conformance_report.py'),
                 '--root', str(root), '--output', str(out)],
                capture_output=True, text=True,
            )
            self.assertNotEqual(res.returncode, 0)

    def test_audit_workflow_is_pr_gated_and_failure_blocks(self):
        self.assertIn('audit.yml', WORKFLOWS)
        audit_path = ROOT / '.github/workflows/audit.yml'
        audit_text = audit_path.read_text(encoding='utf-8')
        self.assertIn('schedule:', audit_text)
        self.assertIn('workflow_dispatch:', audit_text)
        jobs = parse_workflow(audit_text)
        terminal = [j for jid, j in jobs.items() if jid not in {n for job in jobs.values() for n in job['needs']}]
        self.assertEqual(len(terminal), 1)
        self.assertIn(terminal[0]['name'], POLICY['required_contexts'])
        self.assertEqual(check_static(POLICY, {w: (ROOT / '.github/workflows' / w).read_text() for w in WORKFLOWS}), [])

        # Prove the PR gate fails when audit fails/cancels/skips or change-detection fails.
        gate_shell = textwrap.dedent(audit_text.split('          AUDIT_RESULT: ${{ needs.audit.result }}\n        run: |\n', 1)[1])
        for changes_res, audit_needed, audit_res, expected_code in (
            ('success', 'true', 'failure', 1),
            ('success', 'true', 'cancelled', 1),
            ('success', 'true', 'skipped', 1),
            ('failure', 'false', 'skipped', 1),
            ('success', 'false', 'skipped', 0),
            ('success', 'true', 'success', 0),
        ):
            with self.subTest(changes=changes_res, needed=audit_needed, audit=audit_res):
                res = subprocess.run(
                    ['bash', '-c', gate_shell],
                    capture_output=True, text=True,
                    env={'CHANGES_RESULT': changes_res, 'AUDIT_NEEDED': audit_needed, 'AUDIT_RESULT': audit_res},
                )
                self.assertEqual(res.returncode, expected_code, res.stdout + res.stderr)

        # Prove dependency changes trigger audit while non-Cargo PRs skip and schedule always runs.
        changes_shell = textwrap.dedent(
            audit_text.split('          HEAD_SHA: ${{ github.sha }}\n        run: |\n', 1)[1].split('\n  audit:\n', 1)[0]
        )
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            def git(*args):
                return subprocess.run(['git', '-C', str(repo), *args], check=True, capture_output=True, text=True)
            git('init', '-b', 'main')
            git('config', 'user.email', 'test@example.com')
            git('config', 'user.name', 'Test')
            (repo / 'README.md').write_text('base\n')
            (repo / 'crates/relay-core').mkdir(parents=True)
            (repo / 'crates/relay-core/Cargo.toml').write_text('[package]\nname = "relay-core"\n')
            git('add', '.')
            git('commit', '-m', 'base')
            base_sha = git('rev-parse', 'HEAD').stdout.strip()
            git('checkout', '-b', 'docs-only')
            (repo / 'README.md').write_text('docs\n')
            git('add', 'README.md')
            git('commit', '-m', 'docs')
            docs_sha = git('rev-parse', 'HEAD').stdout.strip()
            git('checkout', '-b', 'dep-edit', base_sha)
            (repo / 'crates/relay-core/Cargo.toml').write_text('[package]\nname = "relay-core"\n# dev dep\n')
            git('add', 'crates/relay-core/Cargo.toml')
            git('commit', '-m', 'dep')
            dep_sha = git('rev-parse', 'HEAD').stdout.strip()
            for event, head_sha, expected in (
                ('pull_request', docs_sha, 'audit=false'),
                ('pull_request', dep_sha, 'audit=true'),
                ('schedule', docs_sha, 'audit=true'),
            ):
                out_file = repo / 'out.txt'
                out_file.write_text('')
                res = subprocess.run(
                    ['bash', '-c', changes_shell],
                    cwd=repo, capture_output=True, text=True,
                    env={'EVENT_NAME': event, 'BASE_SHA': base_sha, 'HEAD_SHA': head_sha,
                         'GITHUB_OUTPUT': str(out_file), 'PATH': os.environ['PATH']},
                )
                self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
                self.assertEqual(out_file.read_text().strip(), expected)


if __name__ == '__main__':
    unittest.main()
