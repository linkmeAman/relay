import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name('check_secrets.py')


class CheckSecretsTests(unittest.TestCase):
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

    def test_clean_repo_and_env_example_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            (root / '.env.example').write_text(
                'RELAY_BIND_ADDR=127.0.0.1:8080\n'
                'RELAY_DEV_DB_PASSWORD=replace-with-local-dev-password\n'
                'RELAY_API_KEY="example-api-key-value"\n'
                'RELAY_SECRET="${RELAY_SECRET_FROM_ENV}"\n'
                'RELAY_TOKEN="changeme-local-token"\n',
                encoding='utf-8',
            )
            (root / 'src').mkdir()
            (root / 'src' / 'lib.rs').write_text(
                'pub fn healthy() -> bool { true }\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(res.stdout.strip(), 'secret scan OK: 2 files scanned')

    def test_committed_env_files_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            secret_val = 'real_db_password_987654321'
            (root / '.env').write_text(f'DB_PASS={secret_val}\n', encoding='utf-8')
            (root / 'server').mkdir()
            (root / 'server' / '.env.local').write_text('', encoding='utf-8')
            (root / '.env.production').write_text('EMPTY=\n', encoding='utf-8')
            (root / '.env.example').write_text('DB_PASS=changeme\n', encoding='utf-8')
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    '.env:1: possible secret (committed-env-file) (SEC-032)',
                    '.env.production:1: possible secret (committed-env-file) (SEC-032)',
                    'server/.env.local:1: possible secret (committed-env-file) (SEC-032)',
                ],
            )
            self.assertNotIn(secret_val, res.stdout + res.stderr)

    def test_private_key_blocks_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            pem_rsa = '-----BEGIN ' + 'RSA PRIVATE KEY-----'
            pem_pkcs8 = '-----BEGIN ' + 'PRIVATE KEY-----'
            pem_ec = '-----BEGIN ' + 'EC PRIVATE KEY-----'
            pem_pub = '-----BEGIN ' + 'PUBLIC KEY-----'
            (root / 'keys.txt').write_text(
                f'{pem_rsa}\n'
                f'{pem_pkcs8}\n'
                f'{pem_ec}\n'
                f'{pem_pub}\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    'keys.txt:1: possible secret (private-key) (SEC-032)',
                    'keys.txt:2: possible secret (private-key) (SEC-032)',
                    'keys.txt:3: possible secret (private-key) (SEC-032)',
                ],
            )
            combined = res.stdout + res.stderr
            self.assertNotIn(pem_rsa, combined)
            self.assertNotIn(pem_pkcs8, combined)
            self.assertNotIn(pem_ec, combined)

    def test_paseto_keys_and_tokens_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            k4_local = 'k4.local.' + 'A' * 43
            k4_secret = 'k4.secret.' + 'B' * 86
            v4_local = 'v4.local.' + 'C' * 75
            v4_public = 'v4.public.' + 'D' * 86
            short_example = 'v4.public.example-token'
            (root / 'tokens.txt').write_text(
                f'{k4_local}\n'
                f'{k4_secret}\n'
                f'{v4_local}\n'
                f'{v4_public}\n'
                f'{short_example}\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    'tokens.txt:1: possible secret (paseto) (SEC-032)',
                    'tokens.txt:2: possible secret (paseto) (SEC-032)',
                    'tokens.txt:3: possible secret (paseto) (SEC-032)',
                    'tokens.txt:4: possible secret (paseto) (SEC-032)',
                ],
            )
            combined = res.stdout + res.stderr
            for tok in (k4_local, k4_secret, v4_local, v4_public):
                self.assertNotIn(tok, combined)

    def test_aws_github_and_slack_tokens_flagged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            aws_val = 'AKIA' + '1234567890ABCDEF'
            gh_val = 'ghp_' + 'aB12cD34eF56gH78iJ90kL12mN34oP56qR78'
            gh_fine = 'ghs_' + 'Z' * 36
            slack_val = 'xoxb-' + '123456789012-123456789012-AbCdEfGhIjKlMnOp'
            slack_user = 'xoxp-' + '9999999999-8888888888-secretpart'
            (root / 'creds.rs').write_text(
                f'const AWS: &str = "{aws_val}";\n'
                f'const GH1: &str = "{gh_val}";\n'
                f'const GH2: &str = "{gh_fine}";\n'
                f'const SL1: &str = "{slack_val}";\n'
                f'const SL2: &str = "{slack_user}";\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    'creds.rs:1: possible secret (aws-access-key) (SEC-032)',
                    'creds.rs:2: possible secret (github-token) (SEC-032)',
                    'creds.rs:3: possible secret (github-token) (SEC-032)',
                    'creds.rs:4: possible secret (slack-token) (SEC-032)',
                    'creds.rs:5: possible secret (slack-token) (SEC-032)',
                ],
            )
            combined = res.stdout + res.stderr
            for val in (aws_val, gh_val, gh_fine, slack_val, slack_user):
                self.assertNotIn(val, combined)

    def test_config_secret_literals_and_placeholders(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            real_pw = 'hunter2-battery-horse'
            real_sec = 'prod_signing_material_99'
            real_tok = 'abcdef0123456789'
            real_key = 'sk_live_9876543210ab'

            (root / 'cfg.toml').write_text(
                f'db_password = "{real_pw}"\n'
                'short_password = "short"\n'
                'ok_password = "changeme-in-prod"\n'
                'ok_secret = "${APP_SECRET_VALUE}"\n',
                encoding='utf-8',
            )
            (root / 'cfg.yaml').write_text(
                f"client_secret: '{real_sec}'\n"
                'api_key: "dev-only-key-value"\n'
                'token: "dummy-token-value"\n',
                encoding='utf-8',
            )
            (root / 'cfg.json').write_text(
                '{\n'
                f'  "access_token": "{real_tok}",\n'
                f'  "api_key": "{real_key}",\n'
                '  "example_token": "example-bearer-value",\n'
                '  "test_secret": "my-test-secret-value",\n'
                '  "mask_secret": "xxxxxxxxxxxx"\n'
                '}\n',
                encoding='utf-8',
            )
            (root / 'src').mkdir()
            (root / 'src' / 'main.rs').write_text(
                'const password: &str = "not-a-config-file-literal";\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    'cfg.json:2: possible secret (config-secret) (SEC-032)',
                    'cfg.json:3: possible secret (config-secret) (SEC-032)',
                    'cfg.toml:1: possible secret (config-secret) (SEC-032)',
                    'cfg.yaml:1: possible secret (config-secret) (SEC-032)',
                ],
            )
            combined = res.stdout + res.stderr
            for val in (real_pw, real_sec, real_tok, real_key):
                self.assertNotIn(val, combined)

    def test_allow_comment_requires_reason_and_scopes_to_line(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            allowed_aws = 'AKIA' + 'ABCDEF1234567890'
            unallowed_aws = 'AKIA' + '0987654321FEDCBA'
            empty_reason_aws = 'AKIA' + '1111222233334444'
            (root / 'fixture.toml').write_text(
                f'key1 = "{allowed_aws}" # secret-scan: allow (synthetic unit test fixture)\n'
                f'key2 = "{empty_reason_aws}" # secret-scan: allow ()\n'
                f'key3 = "{unallowed_aws}"\n',
                encoding='utf-8',
            )
            git('add', '.')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            lines = res.stdout.strip().splitlines()
            self.assertEqual(
                lines,
                [
                    'fixture.toml:2: possible secret (aws-access-key) (SEC-032)',
                    'fixture.toml:3: possible secret (aws-access-key) (SEC-032)',
                ],
            )
            combined = res.stdout + res.stderr
            for val in (allowed_aws, unallowed_aws, empty_reason_aws):
                self.assertNotIn(val, combined)

    def test_skipped_paths_binaries_and_untracked_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            secret_tok = 'AKIA' + 'AAAABBBBCCCCDDDD'
            skipped = {
                'prj-docs/03_technology_stack.md': f'{secret_tok}\n',
                'apps/mobile/lib/bridge/generated/api.dart': f'{secret_tok}\n',
                'crates/relay-bridge/src/frb_generated.rs': f'{secret_tok}\n',
                'Cargo.lock': f'password = "{secret_tok}"\n',
                'apps/mobile/pubspec.lock': f'token: "{secret_tok}"\n',
                'package-lock.json': f'{{"api_key": "{secret_tok}"}}\n',
                'docs/governance/enforcement/scripts/fixtures/sample.toml': f'secret = "{secret_tok}"\n',
                'docs/governance/enforcement/scripts/check_secrets.py': f'PAT = "{secret_tok}"\n',
                'docs/governance/enforcement/scripts/test_check_secrets.py': f'VAL = "{secret_tok}"\n',
                'clean.toml': 'name = "relay"\n',
            }
            for rel, content in skipped.items():
                path = root / rel
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding='utf-8')

            png = root / 'assets' / 'logo.png'
            png.parent.mkdir(parents=True, exist_ok=True)
            png.write_bytes(b'\x89PNG\r\n\x1a\n' + secret_tok.encode('ascii'))

            bin_blob = root / 'assets' / 'blob.dat'
            bin_blob.write_bytes(b'\x00\x01\x02' + secret_tok.encode('ascii'))

            git('add', '.')

            # Untracked .env and untracked file with secret must never be scanned.
            (root / '.env').write_text(f'PASSWORD="{secret_tok}"\n', encoding='utf-8')
            (root / 'untracked.toml').write_text(f'secret = "{secret_tok}"\n', encoding='utf-8')

            res = self.run_checker(root)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertEqual(res.stdout.strip(), 'secret scan OK: 1 files scanned')

    def test_protocol_fixtures_skip_only_config_secret_heuristic(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            git = self.init_repo(root)
            http_dir = root / 'docs' / 'protocol' / 'fixtures' / 'http'
            ws_dir = root / 'docs' / 'protocol' / 'fixtures' / 'ws'
            http_dir.mkdir(parents=True, exist_ok=True)
            ws_dir.mkdir(parents=True, exist_ok=True)

            (http_dir / 'login_request.json').write_text(
                '{\n  "handle": "alice_1",\n  "password": "correct-horse-battery-staple"\n}\n',
                encoding='utf-8',
            )
            (ws_dir / 'auth_refresh.json').write_text(
                '{\n  "payload": {\n    "access_token": "v4.public.fixture-access-token"\n  }\n}\n',
                encoding='utf-8',
            )
            git('add', '.')

            ok_res = self.run_checker(root)
            self.assertEqual(ok_res.returncode, 0, ok_res.stdout + ok_res.stderr)
            self.assertEqual(ok_res.stdout.strip(), 'secret scan OK: 2 files scanned')

            pem_block = '-----BEGIN ' + 'PRIVATE KEY-----'
            aws_val = 'AKIA' + '1234567890ABCDEF'
            paseto_val = 'v4.public.' + 'A' * 64
            gh_val = 'ghp_' + 'aB12cD34eF56gH78iJ90kL12mN34oP56qR78'
            slack_val = 'xoxb-' + '123456789012-123456789012-AbCdEfGhIjKlMnOp'
            (http_dir / 'bad_key.json').write_text(
                f'{{\n  "key": "{pem_block}"\n}}\n',
                encoding='utf-8',
            )
            (ws_dir / 'bad_tokens.json').write_text(
                f'{{\n'
                f'  "aws": "{aws_val}",\n'
                f'  "paseto": "{paseto_val}",\n'
                f'  "gh": "{gh_val}",\n'
                f'  "slack": "{slack_val}"\n'
                f'}}\n',
                encoding='utf-8',
            )
            git('add', '.')

            fail_res = self.run_checker(root)
            self.assertEqual(fail_res.returncode, 1, fail_res.stdout + fail_res.stderr)
            self.assertEqual(
                fail_res.stdout.strip().splitlines(),
                [
                    'docs/protocol/fixtures/http/bad_key.json:2: possible secret (private-key) (SEC-032)',
                    'docs/protocol/fixtures/ws/bad_tokens.json:2: possible secret (aws-access-key) (SEC-032)',
                    'docs/protocol/fixtures/ws/bad_tokens.json:3: possible secret (paseto) (SEC-032)',
                    'docs/protocol/fixtures/ws/bad_tokens.json:4: possible secret (github-token) (SEC-032)',
                    'docs/protocol/fixtures/ws/bad_tokens.json:5: possible secret (slack-token) (SEC-032)',
                ],
            )
            combined = fail_res.stdout + fail_res.stderr
            for secret_val in (pem_block, aws_val, paseto_val, gh_val, slack_val):
                self.assertNotIn(secret_val, combined)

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
