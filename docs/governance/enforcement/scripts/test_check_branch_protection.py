import copy
import json
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path

from check_branch_protection import check_live, check_static, parse_workflow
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
            'required_pull_request_reviews': {'required_approving_review_count': 0},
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

    def test_ci_live_skip_and_api_failures(self):
        source = (ROOT / '.github/workflows/governance.yml').read_text()
        shell = textwrap.dedent(source.rsplit('        run: |\n', 1)[1])
        cases = [('', 'gh() { return 99; }', '::notice::BRANCH_PROTECTION_TOKEN', 0),
                 ('fixture', 'gh() { return 1; }', '::error::WF-002:', 1),
                 ('fixture', 'gh() { [[ "$2" == */protection ]]; }', '::error::WF-003:', 1)]
        with tempfile.TemporaryDirectory() as tmp:
            for token, stub, message, code in cases:
                with self.subTest(message=message):
                    result = subprocess.run(['bash', '-c', stub + '\n' + shell], capture_output=True, text=True,
                                            env={'GH_TOKEN': token, 'REPO': 'owner/repo', 'RUNNER_TEMP': tmp})
                    self.assertEqual(result.returncode, code, result.stdout + result.stderr)
                    self.assertIn(message, result.stdout)


if __name__ == '__main__':
    unittest.main()
