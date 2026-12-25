import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from conformance_report import SEC001_VERIFIED_PROBES, scan_ce003, tokenize_rust

SCRIPT = Path(__file__).with_name('conformance_report.py')


def make_rule(rule_id, level='MUST', enforced_by='review:Checked?', gate='G0', title='Rule title'):
    return (
        f'### {rule_id} — {title}\n'
        f'- **Level:** {level}\n'
        f'- **Rule:** Something {level} happen.\n'
        f'- **Why:** Reason.\n'
        f'- **Source:** GOV\n'
        f'- **Enforced by:** {enforced_by}\n'
        f'- **Gate:** {gate}\n\n'
    )


def logs_only_fixed_literals(args):
    """True if each argument is `"literal"` or `field = "literal"` with no format capture."""
    parts = [[]]
    for token in tokenize_rust(args):
        if token.value == ',':
            parts.append([])
        else:
            parts[-1].append(token)
    for part in parts:
        if len(part) == 3 and part[0].kind == 'word' and part[1].value == '=':
            part = part[2:]
        # `{{` is an escaped brace; any other `{` captures a value.
        if [t.kind for t in part] != ['string'] or '{' in part[0].value.replace('{{', ''):
            return False
    return True


class ConformanceReportTests(unittest.TestCase):
    def test_ce003_external_test_modules(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / 'crates' / 'relay-core' / 'src'
            files = {
                'lib.rs': '#[cfg(test)]\nmod unit;\nmod feature;\nmod production;\n'
                          '#[cfg(test)] mod inline { mod child; }\n'
                          '#[cfg(not(test))] mod not_test;\n'
                          '#[cfg(any(test, feature = "x"))] mod any_test;\n'
                          '#[cfg(all(feature = "x", all(test, unix)))]\n'
                          '// comment\n#[allow(dead_code)]\n#[path = "custom.rs"]\nmod custom;\n'
                          'const TEXT: &str = "#[cfg(test)] mod fake;";\nmod fake;\n',
                'unit.rs': 'mod nested;\nfn test() { Some(1).unwrap(); }\n',
                'unit/nested/mod.rs': 'mod deeper;\nfn test() { panic!(); }\n',
                'unit/nested/deeper.rs': 'fn test() { Some(1).expect("test"); }\n',
                'feature.rs': '#[cfg(test)] mod tests;\n#[cfg(test)] mod directory;\n',
                'feature/tests.rs': 'fn test() { Some(1).unwrap(); }\n',
                'feature/directory/mod.rs': 'fn test() { panic!(); }\n',
                'inline/child.rs': 'fn test() { panic!(); }\n',
                'custom.rs': 'fn test() { Some(1).unwrap(); }\n',
                'production.rs': 'mod tests;\n',
                'production/tests.rs': 'fn production() { Some(1).unwrap(); }\n',
                'not_test.rs': 'fn production() { panic!(); }\n',
                'any_test.rs': 'fn production() { Some(1).expect("x"); }\n',
                'fake.rs': 'fn production() { Some(1).unwrap(); }\n',
            }
            for name, content in files.items():
                path = src / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding='utf-8')

            findings = scan_ce003(root)
            self.assertEqual(len(findings), 4, findings)
            for name in ('production/tests.rs', 'not_test.rs', 'any_test.rs', 'fake.rs'):
                self.assertTrue(any(f'/src/{name}:' in finding for finding in findings), name)

    def test_ce003_test_module_path_from_non_mod_file(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / 'crates' / 'relay-core' / 'src'
            src.mkdir(parents=True)
            (src / 'feature.rs').write_text(
                '#[cfg(test)] #[path = "elsewhere.rs"] pub(crate) mod checks;\n', encoding='utf-8'
            )
            (src / 'elsewhere.rs').write_text('fn test() { panic!(); }\n', encoding='utf-8')
            self.assertEqual(scan_ce003(root), [])

    def test_ce003_shared_file_is_still_scanned_in_production(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            src = root / 'crates' / 'relay-core' / 'src'
            src.mkdir(parents=True)
            (src / 'lib.rs').write_text(
                '#[cfg(test)] #[path = "shared.rs"] mod test_copy;\nmod shared;\n', encoding='utf-8'
            )
            (src / 'shared.rs').write_text('fn production() { panic!(); }\n', encoding='utf-8')
            self.assertEqual(len(scan_ce003(root)), 1)

    def make_repo(self, root: Path, rules_by_file=None):
        gov = root / 'docs' / 'governance'
        (gov / 'enforcement' / 'scripts').mkdir(parents=True, exist_ok=True)
        (root / '.github' / 'workflows').mkdir(parents=True, exist_ok=True)
        (root / 'scripts').mkdir(parents=True, exist_ok=True)
        (gov / '00_README.md').write_text(
            '# README\n```markdown\n' + make_rule('ARC-001', enforced_by='ci:missing-in-readme') + '```\n',
            encoding='utf-8',
        )
        for name, content in (rules_by_file or {}).items():
            (gov / name).write_text(
                f'# {name}\n\n## Rules\n\n{content}\n## New decisions introduced by this file\n- None.\n',
                encoding='utf-8',
            )

    def run_script(self, root: Path, *extra_args):
        out = root / 'docs' / 'governance' / 'CONFORMANCE.md'
        cmd = [sys.executable, str(SCRIPT), '--root', str(root), '--output', str(out), *extra_args]
        res = subprocess.run(cmd, capture_output=True, text=True)
        report = out.read_text(encoding='utf-8') if out.exists() else ''
        return res, report

    def test_status_classification_and_backlog_grouping(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '01_decision_governance.md': (
                    make_rule('DEC-001', 'MUST', 'ci:rust-ci.yml; ci:cargo-test; review:Checked?', 'G0', 'Enforced via CI')
                    + make_rule('DEC-002', 'MUST', 'ci:rust-ci.yml; ci:todo-check', 'G1', 'Partial CI')
                    + make_rule('DEC-003', 'MUST', 'ci:todo-check; test:missing_one', 'G2', 'Missing auto')
                    + make_rule('DEC-004', 'MUST NOT', 'ci:todo-check', 'G2', 'Missing must not')
                    + make_rule('DEC-005', 'MUST', 'review:Human only', 'G1', 'Review only')
                    + make_rule('DEC-006', 'MUST', 'ci:future-only-check', 'G5', 'Deferred to G5')
                ),
                '02_architecture.md': (
                    make_rule('ARC-001', 'MUST', 'lint:clippy::unwrap_used; test:my-feature', 'G2', 'Lint and test')
                ),
            })
            (root / '.github' / 'workflows' / 'rust-ci.yml').write_text(
                '# comment ci:todo-check should be ignored\nname: Rust CI\njobs:\n  rust-ci:\n    steps:\n      - run: cargo test --workspace\n',
                encoding='utf-8',
            )
            (root / 'Cargo.toml').write_text(
                '[workspace]\nmembers = []\n\n[workspace.lints.clippy]\nunwrap_used = "deny"\n',
                encoding='utf-8',
            )
            test_file = root / 'crates' / 'relay-core' / 'tests' / 'core.rs'
            test_file.parent.mkdir(parents=True)
            test_file.write_text('#[test]\nfn verifies_my_feature_behavior() {}\n', encoding='utf-8')

            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('Generated file', report)
            self.assertIn('conformance_report.py', report)
            self.assertIn('| `01_decision_governance.md` | 5 | 1 | 1 | 2 | 1 | 1 | 6 |', report)
            self.assertIn('| `02_architecture.md` | 1 | 1 | 0 | 0 | 0 | 0 | 1 |', report)
            backlog_only = report.split('## Build backlog')[1].split('## Code-level')[0]
            self.assertNotIn('DEC-001', backlog_only)
            self.assertNotIn('ARC-001', backlog_only)
            self.assertNotIn('ci:future-only-check', backlog_only)
            # Most-referenced missing check: ci:todo-check (3 rules: DEC-002, DEC-003, DEC-004) before test:missing_one (1 rule: DEC-003)
            self.assertLess(backlog_only.index('ci:todo-check'), backlog_only.index('test:missing_one'))
            self.assertIn('DEC-005', backlog_only)

            strict_res, _ = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(strict_res.returncode, 1)

    def test_lint_and_dart_test_matching(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '08_ui_design_and_decisions.md': (
                    make_rule('UID-001', 'MUST', 'lint:prefer_const_constructors; test:theme-widget', 'G2')
                    + make_rule('UID-002', 'MUST', 'lint:missing-docs', 'G2')
                ),
            })
            ao = root / 'apps' / 'mobile' / 'analysis_options.yaml'
            ao.parent.mkdir(parents=True)
            ao.write_text('linter:\n  rules:\n    prefer_const_constructors: true\n', encoding='utf-8')
            dt = root / 'apps' / 'mobile' / 'test' / 'theme_widget_test.dart'
            dt.parent.mkdir(parents=True)
            dt.write_text("void main() { testWidgets('theme widget renders', (t) async {}); }\n", encoding='utf-8')

            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 0)
            # UID-001 should be ENFORCED, UID-002 MISSING (lint:missing-docs)
            backlog = report.split('## Build backlog')[1].split('## Code-level')[0]
            self.assertNotIn('UID-001', backlog)
            self.assertIn('UID-002', backlog)
            self.assertIn('lint:missing-docs', backlog)

    def test_strict_passes_when_only_deferred_gaps_exist(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '01_decision_governance.md': (
                    make_rule('DEC-001', 'MUST', 'review:Manual check', 'G0')
                    + make_rule('DEC-002', 'MUST', 'ci:future-job', 'G5')
                ),
            })
            res, _ = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)

    def test_code_violation_scans_a_through_d(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '02_architecture.md': make_rule('ARC-001', 'MUST', 'review:ok', 'G0'),
            })
            # (a) ARC-022: valid owner + invalid cross-table write + SQL clauses that must NOT false-positive
            pg = root / 'server' / 'relay-server' / 'src' / 'infrastructure' / 'postgres'
            pg.mkdir(parents=True)
            (pg / 'auth.rs').write_text(
                'fn q() {\n'
                '    let _ = "INSERT INTO email_tokens (id) VALUES ($1)";\n'
                '    let _ = "INSERT INTO users (id) VALUES ($1)";\n'
                '}\n',
                encoding='utf-8',
            )
            (pg / 'outbox.rs').write_text(
                'fn q() {\n'
                '    let _ = "SELECT id FROM outbox_events FOR UPDATE SKIP LOCKED";\n'
                '    let _ = "INSERT INTO user_event_counters (id) VALUES ($1) ON CONFLICT (id) DO UPDATE SET last_event_seq = 1";\n'
                '}\n',
                encoding='utf-8',
            )
            # (b) ARC-019: complete module vs incomplete module
            mods = root / 'server' / 'relay-server' / 'src' / 'modules'
            for f in ('mod.rs', 'model.rs', 'error.rs', 'ports.rs', 'service.rs'):
                (mods / 'users').mkdir(parents=True, exist_ok=True)
                (mods / 'users' / f).write_text('', encoding='utf-8')
            for f in ('mod.rs', 'model.rs', 'error.rs', 'ports.rs'):
                (mods / 'messaging').mkdir(parents=True, exist_ok=True)
                (mods / 'messaging' / f).write_text('', encoding='utf-8')
            # (c) CE-003: production unwrap/expect/panic vs cfg(test), frb_generated, comments, strings
            core_src = root / 'crates' / 'relay-core' / 'src'
            core_src.mkdir(parents=True)
            (core_src / 'lib.rs').write_text(
                'fn bad(x: Option<i32>) -> i32 {\n'
                '    // x.unwrap() in comment is fine\n'
                '    let _s = "panic!(in string)";\n'
                '    x.unwrap()\n'
                '}\n'
                '#[cfg(test)]\n'
                'mod tests {\n'
                '    #[test]\n'
                '    fn ok_in_test() { Some(1).unwrap(); panic!("ok"); }\n'
                '}\n',
                encoding='utf-8',
            )
            bridge_src = root / 'crates' / 'relay-bridge' / 'src'
            bridge_src.mkdir(parents=True)
            (bridge_src / 'frb_generated.rs').write_text('fn gen() { Some(1).unwrap(); }\n', encoding='utf-8')
            # (d) SEC-001: tracing/log mentioning sensitive keywords
            (core_src / 'obs.rs').write_text(
                'fn log_bad(token: &str) {\n'
                '    tracing::info!(user_id = 1, "safe log");\n'
                '    tracing::warn!(token = %token, "bad log");\n'
                '}\n',
                encoding='utf-8',
            )

            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 0)
            # (a) users in auth.rs flagged; user_event_counters in outbox.rs flagged; FOR UPDATE SKIP LOCKED NOT flagged
            self.assertIn('auth.rs:3:', report)
            self.assertNotIn('auth.rs:2:', report)
            self.assertNotIn('outbox.rs:2:', report)
            self.assertIn('outbox.rs:3:', report)
            # (b) messaging missing service.rs flagged; users NOT flagged
            self.assertIn('messaging', report)
            self.assertIn('service.rs', report)
            # (c) lib.rs:4 flagged; line 9 (cfg(test)) and frb_generated.rs NOT flagged
            self.assertIn('crates/relay-core/src/lib.rs:4:', report)
            self.assertNotIn('crates/relay-core/src/lib.rs:9:', report)
            self.assertNotIn('frb_generated.rs', report)
            # (d) obs.rs:3 flagged; line 2 NOT flagged
            self.assertIn('crates/relay-core/src/obs.rs:3:', report)
            self.assertNotIn('crates/relay-core/src/obs.rs:2:', report)

            strict_res, _ = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(strict_res.returncode, 1)

    def test_arc022_email_codes_owned_by_auth(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '02_architecture.md': make_rule('ARC-022', 'MUST', 'review:ok', 'G2'),
            })
            pg = root / 'server' / 'relay-server' / 'src' / 'infrastructure' / 'postgres'
            pg.mkdir(parents=True)
            (pg / 'email_codes.rs').write_text(
                'fn q() {\n'
                '    let _ = "INSERT INTO email_codes (id) VALUES ($1)";\n'
                '    let _ = "UPDATE email_codes SET used_at = $1";\n'
                '    let _ = "DELETE FROM email_codes WHERE id IN (SELECT id FROM email_codes)";\n'
                '    let _ = "INSERT INTO users (id) VALUES ($1)";\n'
                '}\n',
                encoding='utf-8',
            )
            (pg / 'users.rs').write_text(
                'fn q() {\n'
                '    let _ = "INSERT INTO email_codes (id) VALUES ($1)";\n'
                '}\n',
                encoding='utf-8',
            )

            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 0)
            self.assertNotIn('email_codes.rs:2:', report)
            self.assertNotIn('email_codes.rs:3:', report)
            self.assertNotIn('email_codes.rs:4:', report)
            self.assertIn('email_codes.rs:5: table `users` belongs to `users`, written in `email_codes.rs`', report)
            self.assertIn('users.rs:2: table `email_codes` belongs to `auth`, written in `users.rs`', report)

            strict_res, _ = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(strict_res.returncode, 1)

    def test_git_protected_files_scan_e(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {'01_decision_governance.md': make_rule('DEC-001', 'MUST', 'review:ok', 'G0')})
            (root / 'prj-docs').mkdir()
            (root / 'prj-docs' / 'spec.md').write_text('v1\n', encoding='utf-8')

            def git(*args):
                subprocess.run(['git', '-C', str(root), *args], check=True, capture_output=True, text=True)

            git('init', '-b', 'main')
            git('config', 'user.email', 'test@example.com')
            git('config', 'user.name', 'Test')
            git('add', '.')
            git('commit', '-m', 'init')
            git('checkout', '-b', 'feat/bad')
            (root / 'prj-docs' / 'spec.md').write_text('v2\n', encoding='utf-8')
            git('add', 'prj-docs/spec.md')
            git('commit', '-m', 'edit prj-docs')

            res, report = self.run_script(root, '--gate', 'G2', '--base-ref', 'main')
            self.assertEqual(res.returncode, 0)
            self.assertIn('prj-docs/spec.md', report)

            strict_res, _ = self.run_script(root, '--gate', 'G2', '--base-ref', 'main', '--strict')
            self.assertEqual(strict_res.returncode, 1)

    def test_wired_script_enforcement_map(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '05_protocol.md': make_rule('PRO-004', 'MUST', 'test:protocol-golden-fixtures', 'G2'),
                '13_workflow.md': (
                    make_rule('WF-005', 'MUST', 'ci:commit-lint', 'G0')
                    + make_rule('WF-031', 'MUST', 'ci:prj-docs-readonly', 'G0')
                ),
            })
            scripts_dir = root / 'docs' / 'governance' / 'enforcement' / 'scripts'
            (scripts_dir / 'check_commit_messages.py').write_text('#!/usr/bin/env python3\n', encoding='utf-8')
            (scripts_dir / 'check_protocol_fixtures.py').write_text('#!/usr/bin/env python3\n', encoding='utf-8')
            # Not wired in workflows yet -> WF-005, WF-031, PRO-004 remain MISSING
            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 0)
            self.assertIn('| `05_protocol.md` | 1 | 0 | 0 | 1 | 0 | 0 | 1 |', report)
            self.assertIn('| `13_workflow.md` | 2 | 0 | 0 | 2 | 0 | 0 | 2 |', report)

            # Wire check_commit_messages.py and check_protocol_fixtures.py (but not check_protected_paths.py)
            (root / '.github' / 'workflows' / 'governance.yml').write_text(
                'jobs:\n  gov:\n    steps:\n'
                '      - run: python3 docs/governance/enforcement/scripts/check_commit_messages.py main..HEAD\n'
                '      - run: python3 docs/governance/enforcement/scripts/check_protocol_fixtures.py\n',
                encoding='utf-8',
            )
            res2, report2 = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res2.returncode, 0)
            self.assertIn('| `05_protocol.md` | 1 | 1 | 0 | 0 | 0 | 0 | 1 |', report2)
            self.assertIn('| `13_workflow.md` | 2 | 1 | 0 | 1 | 0 | 0 | 2 |', report2)

    def test_postgres_migrations_and_sqlx_prepare_workflow_mapping(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_repo(root, {
                '04_backend.md': make_rule('BE-035', 'MUST', 'review:ok; ci:sqlx-offline-query-check', 'G2'),
                '10_testing_quality.md': (
                    make_rule('TST-036', 'MUST', 'ci:sqlx-offline-check', 'G2')
                    + make_rule('TST-037', 'MUST', 'ci:postgres-migration-check', 'G2')
                ),
                '12_release_gates.md': make_rule('REL-017', 'MUST', 'gate-review:G2; ci:postgres-migration-check; ci:sqlx-offline-check', 'G2'),
                '13_workflow.md': make_rule('WF-025', 'MUST', 'ci:sqlx-prepare-check; ci:rust-ci.yml', 'G2'),
            })
            # Without --target-version (no N-1 run) or cargo sqlx prepare --check, REL-017 and TST-037 stay non-enforced.
            (root / '.github' / 'workflows' / 'rust-ci.yml').write_text(
                'name: Rust CI\njobs:\n  postgres-migrations:\n    steps:\n'
                '      - run: cargo sqlx migrate run --source server/relay-server/migrations\n',
                encoding='utf-8',
            )
            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 0)
            backlog = report.split('## Build backlog')[1].split('## Code-level')[0]
            self.assertIn('TST-037', backlog)
            self.assertIn('REL-017', backlog)
            self.assertIn('BE-035', backlog)

            # With fresh + --target-version N-1 migration and cargo sqlx prepare --workspace --check, all enforce.
            (root / '.github' / 'workflows' / 'rust-ci.yml').write_text(
                'name: Rust CI\njobs:\n  postgres-migrations:\n    steps:\n'
                '      - run: cargo sqlx migrate run --source server/relay-server/migrations\n'
                '      - run: cargo sqlx migrate run --source server/relay-server/migrations --target-version "$prev"\n'
                '      - run: cargo sqlx prepare --workspace --check -- --all-targets\n',
                encoding='utf-8',
            )
            res2, report2 = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(res2.returncode, 0, report2)
            backlog2 = report2.split('## Build backlog')[1].split('## Code-level')[0]
            self.assertNotIn('BE-035', backlog2)
            self.assertNotIn('TST-036', backlog2)
            self.assertNotIn('TST-037', backlog2)
            self.assertNotIn('REL-017', backlog2)
            self.assertNotIn('WF-025', backlog2)

    def _setup_probe_repo(self, root: Path):
        self.make_repo(root, {
            '09_security_privacy.md': make_rule('SEC-001', 'MUST NOT', 'review:ok', 'G2'),
        })
        (root / 'server' / 'relay-server').mkdir(parents=True, exist_ok=True)
        (root / 'server' / 'relay-server' / 'Cargo.toml').write_text('[package]\nname = "relay-server"\n', encoding='utf-8')
        redact = root / 'server' / 'relay-server' / 'src' / 'telemetry' / 'redact.rs'
        redact.parent.mkdir(parents=True, exist_ok=True)
        redact.write_text('fn t() {\n    tracing::info!(token = "secret-val", "concurrent_event");\n}\n', encoding='utf-8')
        integ = root / 'server' / 'relay-server' / 'tests' / 'telemetry_redaction.rs'
        integ.parent.mkdir(parents=True, exist_ok=True)
        integ.write_text(
            'fn t() {\n'
            '    tracing::info!(\n'
            '        password = password,\n'
            '        access_token = %access_token,\n'
            '        authorization = %format!("Bearer {access_token}"),\n'
            '        body = body,\n'
            '        "telemetry_redaction_probe"\n'
            '    );\n'
            '}\n',
            encoding='utf-8',
        )
        return redact, integ

    def test_sec001_verified_probes_classified(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self._setup_probe_repo(root)
            res, report = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn('- None.', report.split('### (d) SEC-001')[1].split('### (e)')[0])
            probes_section = report.split('## Verified redaction probes (SEC-001)')[1]
            self.assertIn('server/relay-server/src/telemetry/redact.rs:2', probes_section)
            self.assertIn('server/relay-server/tests/telemetry_redaction.rs:2', probes_section)

        repo_root = Path(__file__).resolve().parents[4]
        res_real = subprocess.run(
            [sys.executable, str(SCRIPT), '--root', str(repo_root), '--output', '-', '--gate', 'G2'],
            capture_output=True, text=True,
        )
        self.assertEqual(res_real.returncode, 0, res_real.stderr)
        real_probes = res_real.stdout.split('## Verified redaction probes (SEC-001)')[1]
        probe_lines = [line for line in real_probes.strip().splitlines() if line.startswith('- ')]
        self.assertEqual(len(probe_lines), 2, real_probes)
        self.assertIn('server/relay-server/src/telemetry/redact.rs:', real_probes)
        self.assertIn('server/relay-server/tests/telemetry_redaction.rs:', real_probes)

    def test_sec001_probe_with_another_macro_is_violation_and_stale(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            redact, _ = self._setup_probe_repo(root)
            redact.write_text('fn t() {\n    tracing::warn!(token = "secret-val", "concurrent_event");\n}\n', encoding='utf-8')
            res, report = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res.returncode, 1)
            self.assertIn('redact.rs:2:', report.split('### (d) SEC-001')[1].split('### (e)')[0])
            self.assertIn('stale SEC-001 probe entry', res.stderr)

    def test_sec001_probe_entries_are_literal_only_or_under_tests(self):
        for path, _, args, _ in SEC001_VERIFIED_PROBES:
            if '/tests/' not in path:
                self.assertTrue(logs_only_fixed_literals(args), f'{path}: {args}')
        self.assertFalse(logs_only_fixed_literals('token = "secret-val" , "{msg}"'))

    def test_sec001_changed_other_file_duplicate_and_stale_caught(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            redact, integ = self._setup_probe_repo(root)
            # Same line in another file and any new log line stay violations
            other = root / 'server' / 'relay-server' / 'tests' / 'other.rs'
            other.write_text('fn x() {\n    tracing::info!(token = "secret-val", "concurrent_event");\n}\n', encoding='utf-8')
            redact.write_text(
                'fn t() {\n    tracing::info!(token = "secret-val", "concurrent_event");\n'
                '    tracing::warn!(secret = "oops", "new");\n}\n',
                encoding='utf-8',
            )
            res_other, report_other = self.run_script(root, '--gate', 'G2', '--strict')
            self.assertEqual(res_other.returncode, 1)
            sec_other = report_other.split('### (d) SEC-001')[1].split('### (e)')[0]
            self.assertIn('tests/other.rs:2:', sec_other)
            self.assertIn('redact.rs:3:', sec_other)
            self.assertNotIn('redact.rs:2:', sec_other)
            self.assertNotIn('other.rs', report_other.split('## Verified redaction probes (SEC-001)')[1])
            other.unlink()

            # Changed probe text -> violation + stale entry error
            redact.write_text('fn t() {\n    tracing::info!(token = "changed", "concurrent_event");\n}\n', encoding='utf-8')
            res_changed, report_changed = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res_changed.returncode, 1)
            self.assertIn('redact.rs:2:', report_changed.split('### (d) SEC-001')[1].split('### (e)')[0])
            self.assertIn('stale SEC-001 probe entry', res_changed.stderr)

            # Duplicate line in the same file -> both stay violations + stale entry error
            redact.write_text(
                'fn t() {\n    tracing::info!(token = "secret-val", "concurrent_event");\n'
                '    tracing::info!(token = "secret-val", "concurrent_event");\n}\n',
                encoding='utf-8',
            )
            res_dup, report_dup = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res_dup.returncode, 1)
            sec_dup = report_dup.split('### (d) SEC-001')[1].split('### (e)')[0]
            self.assertIn('redact.rs:2:', sec_dup)
            self.assertIn('redact.rs:3:', sec_dup)
            self.assertIn('stale SEC-001 probe entry', res_dup.stderr)

            # Stale entry when probe file is missing
            self._setup_probe_repo(root)
            integ.unlink()
            res_stale, _ = self.run_script(root, '--gate', 'G2')
            self.assertEqual(res_stale.returncode, 1)
            self.assertIn('telemetry_redaction.rs', res_stale.stderr)

    def test_sec001_multiline_probe_changed_or_added_arg_is_violation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _, integ = self._setup_probe_repo(root)
            for body in (
                'fn t() {\n'
                '    tracing::info!(\n'
                '        password = other_password,\n'
                '        access_token = %access_token,\n'
                '        authorization = %format!("Bearer {access_token}"),\n'
                '        body = body,\n'
                '        "telemetry_redaction_probe"\n'
                '    );\n'
                '}\n',
                'fn t() {\n'
                '    tracing::info!(\n'
                '        password = password,\n'
                '        access_token = %access_token,\n'
                '        authorization = %format!("Bearer {access_token}"),\n'
                '        body = body,\n'
                '        extra_secret = "x",\n'
                '        "telemetry_redaction_probe"\n'
                '    );\n'
                '}\n',
            ):
                integ.write_text(body, encoding='utf-8')
                res, report = self.run_script(root, '--gate', 'G2')
                self.assertEqual(res.returncode, 1)
                self.assertIn('telemetry_redaction.rs:2:', report.split('### (d) SEC-001')[1].split('### (e)')[0])
                self.assertNotIn('telemetry_redaction.rs', report.split('## Verified redaction probes (SEC-001)')[1])
                self.assertIn('stale SEC-001 probe entry', res.stderr)


if __name__ == '__main__':
    unittest.main()
