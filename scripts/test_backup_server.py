#!/usr/bin/env python3
"""Tests for ADR-082. Run with python3 -m unittest scripts/test_backup_server.py."""

import contextlib
import datetime as dt
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import isolated_stack

SCRIPT = Path(__file__).with_name("backup-server.py")
spec = importlib.util.spec_from_file_location("backup_server", SCRIPT)
backup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(backup)


class BackupFixture:
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        for tool in ("bash", "cat", "sleep", "tee", "mktemp", "mkfifo", "rm"):
            executable = shutil.which(tool)
            if executable:
                (self.bin / tool).symlink_to(executable)
        (self.bin / "python3").symlink_to(sys.executable)
        self.dest = self.root / "copies"
        self.key = self.root / "key"
        self.hosts = self.root / "known hosts"
        self.key.write_text("key")
        self.hosts.write_text("host")
        self.key.chmod(0o600)
        self.hosts.chmod(0o600)
        self.settings = self.root / "settings ' $(touch should-not-exist)"
        self.tokens = self.root / "more settings"
        self.settings.write_text("SETTING=secret-settings\n")
        self.tokens.write_text("secret-token")
        self.config = {**backup.EXAMPLE, "ssh_target": "user@example.invalid",
                       "ssh_key": str(self.key), "host_keys": str(self.hosts),
                       "destination": str(self.dest), "database": "db ' ; $()",
                       "recipient": "age1example", "server_release": "test-release",
                       "files": {"settings": str(self.settings), "second": str(self.tokens)}}
        self.config_path = self.root / "config.json"
        self.save_config()
        self.program("ssh", '''#!/bin/sh
for last do :; done
case "$last" in *'set -o pipefail'*)
    if [ "$FAIL" = transfer ]; then printf 'age-encryption.org/v1\\ncut'; exit 0; fi;;
esac
exec /bin/sh -c "$last"
''')
        self.program("psql", '''#!/bin/sh
if [ "$FAIL" = inventory ]; then exit 1; fi
case "$*" in *pg_largeobject_metadata*) printf t; exit 0;; esac
printf '%s' "$INVENTORY"
''')
        self.program("pg_dump", '''#!/bin/sh
if [ "$FAIL" = change ]; then printf SETTING=changed > "$SETTINGS"; fi
printf dump
[ "$FAIL" != dump ]
''')
        self.program("pg_dumpall", '''#!/bin/sh
printf globals
[ "$FAIL" != globals ]
''')
        self.program("sha256sum", f'''#!{sys.executable}
import hashlib, os, sys
print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest() + "  -")
sys.exit(1 if os.environ.get("FAIL") == "checksum" else 0)
''')
        self.program("age", '''#!/bin/sh
if [ "$FAIL" = age ]; then cat >/dev/null; exit 1; fi
if [ "$FAIL" = hold ]; then : > "$MARKER"; while [ -f "$MARKER" ] && [ ! -f "$RELEASE" ]; do sleep 0.05; done; fi
data=$(cat)
if [ "$FAIL" = age-settings ] && [ "$data" = SETTING=secret-settings ]; then exit 1; fi
if [ "$FAIL" = age-token ] && [ "$data" = secret-token ]; then exit 1; fi
printf 'age-encryption.org/v1\\n'
printf '%s' "$data"
''')
        self.env = {**os.environ, "PATH": str(self.bin),
                    "INVENTORY": json.dumps({"version": "17", "databases": [self.config["database"]],
                                             "extensions": {"plpgsql": "1.0"}, "tablespaces": 0, "roles": [{"rolname": "relay"}]}),
                    "MARKER": str(self.root / "marker"), "RELEASE": str(self.root / "release"),
                    "SETTINGS": str(self.settings)}

    def program(self, name, content):
        path = self.bin / name
        path.write_text(content)
        path.chmod(0o700)

    def save_config(self):
        self.config_path.write_text(json.dumps(self.config))
        self.config_path.chmod(0o600)

    def run_backup(self, fail="", timeout=15, daily=False):
        return subprocess.run([sys.executable, str(SCRIPT), str(self.config_path), *(["--daily"] if daily else [])],
                              env={**self.env, "FAIL": fail}, capture_output=True, text=True, timeout=timeout)

    def copies(self):
        return [p for p in self.dest.iterdir() if backup.good_copy(p)]

    def close_process(self, process):
        (self.root / "release").touch()
        if process.poll() is None:
            process.kill()
        process.communicate(timeout=10)


class BackupTest(BackupFixture, unittest.TestCase):
    def test_interrupted_first_cleanup_stops_capture(self):
        errors = io.StringIO()
        with mock.patch.object(sys, "argv", [str(SCRIPT), str(self.config_path)]), \
             mock.patch.object(backup.signal, "signal"), \
             mock.patch.object(backup, "cleanup", side_effect=[backup.Failure("backup interrupted"), None]) as cleanup, \
             mock.patch.object(backup, "capture") as capture, contextlib.redirect_stderr(errors):
            self.assertEqual(backup.main(), 1)
        capture.assert_not_called()
        self.assertEqual(cleanup.call_count, 2)
        self.assertIn("FAIL backup interrupted", errors.getvalue())

    def test_failure_record_write_error_keeps_original_reason(self):
        errors = io.StringIO()
        with mock.patch.object(sys, "argv", [str(SCRIPT), str(self.config_path)]), \
             mock.patch.object(backup.signal, "signal"), \
             mock.patch.object(backup, "cleanup", return_value=None), \
             mock.patch.object(backup, "capture", side_effect=backup.Failure("transfer failed")), \
             mock.patch.object(backup, "write_json", side_effect=OSError("disk full")), \
             contextlib.redirect_stderr(errors):
            self.assertEqual(backup.main(), 1)
        self.assertIn("FAIL transfer failed", errors.getvalue())

    def test_failed_cleanup_and_unreadable_copies_keep_original_reason(self):
        errors = io.StringIO()
        with mock.patch.object(sys, "argv", [str(SCRIPT), str(self.config_path)]), \
             mock.patch.object(backup.signal, "signal"), \
             mock.patch.object(backup, "cleanup", side_effect=[None, OSError("cleanup")]), \
             mock.patch.object(backup, "capture", side_effect=backup.Failure("transfer failed")), \
             mock.patch.object(backup, "newest_copy", side_effect=OSError("unreadable")), \
             contextlib.redirect_stderr(errors):
            self.assertEqual(backup.main(), 1)
        self.assertIn("FAIL transfer failed; retention cleanup failed; newest copy unknown", errors.getvalue())
        self.assertIn("transfer failed", json.loads((self.dest / "last-failure.json").read_text())["reason"])

    def test_success_and_private_metadata(self):
        self.config["files"]["more_settings"] = str(self.settings)
        self.save_config()
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.copies()), 1)
        copy = self.copies()[0]
        manifest = json.loads((copy / "manifest.json").read_text())
        self.assertEqual(manifest["inventory"]["databases"], [self.config["database"]])
        self.assertEqual(set(manifest["items"]), {"database.age", "globals.age", "settings.age", "second.age", "more_settings.age"})
        self.assertEqual((self.dest.stat().st_mode & 0o777), 0o700)
        self.assertTrue((self.dest / ".relay-backup").is_file())
        self.assertFalse((self.dest / "last-success.json").exists())
        self.assertNotIn("secret-", result.stdout + result.stderr + (copy / "manifest.json").read_text())
        for value in (b"secret-settings", b"secret-token"):
            self.assertNotIn(hashlib.sha256(value).hexdigest(),
                             result.stdout + result.stderr + (copy / "manifest.json").read_text())
        self.assertFalse((Path.cwd() / "should-not-exist").exists())

    def test_failures_never_publish_and_keep_previous(self):
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        original = self.copies()[0]
        stamp = (dt.datetime.strptime(original.name, backup.FORMAT) - dt.timedelta(days=1)).strftime(backup.FORMAT)
        manifest_path = original / "manifest.json"
        manifest = json.loads(manifest_path.read_text())
        manifest["started"] = stamp
        manifest_path.write_text(json.dumps(manifest))
        original = original.rename(self.dest / stamp)
        for fail in ("inventory", "dump", "globals", "age", "age-settings", "age-token", "checksum", "transfer"):
            with self.subTest(fail=fail):
                result = self.run_backup(fail)
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(self.copies(), [original])
                self.assertNotIn("secret-", result.stdout + result.stderr)
                self.assertTrue((self.dest / "last-failure.json").is_file())
        self.settings.unlink()
        self.assertNotEqual(self.run_backup().returncode, 0)
        self.assertEqual(self.copies(), [original])
        self.settings.write_text("SETTING=secret-settings\n")
        self.tokens.unlink()
        self.assertNotEqual(self.run_backup().returncode, 0)
        self.assertEqual(self.copies(), [original])

    def test_missing_age_and_unsupported_inventory(self):
        (self.bin / "age").unlink()
        result = self.run_backup()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("age is missing", result.stderr)
        self.env["INVENTORY"] = json.dumps({"version": "17", "databases": ["other"],
                                            "extensions": {"plpgsql": "1.0", "other": "1"}, "tablespaces": 0})
        self.program("age", "#!/bin/sh\ncat\n")
        self.assertNotEqual(self.run_backup().returncode, 0)
        self.assertEqual(self.copies(), [])

    def test_private_files_and_folder(self):
        for path in (self.config_path, self.key, self.hosts):
            with self.subTest(path=path.name):
                path.chmod(0o644)
                self.assertNotEqual(self.run_backup().returncode, 0)
                path.chmod(0o600)
        self.dest.mkdir(mode=0o755, exist_ok=True)
        self.dest.chmod(0o755)
        self.assertNotEqual(self.run_backup().returncode, 0)
        self.dest.chmod(0o700)
        self.root.chmod(0o755)
        self.assertNotEqual(self.run_backup().returncode, 0)
        self.root.chmod(0o700)

    def test_local_paths_must_be_absolute(self):
        for field in ("destination", "ssh_key", "host_keys"):
            with self.subTest(field=field):
                original = self.config[field]
                self.config[field] = "relative/path"
                self.save_config()
                result = self.run_backup()
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(f"FAIL {field} must be an absolute local path", result.stderr)
                self.config[field] = original
        self.save_config()

    def test_local_paths_expand_home(self):
        self.env["HOME"] = str(self.root)
        self.config.update(destination="~/copies", ssh_key="~/key", host_keys="~/known hosts")
        self.save_config()
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.copies()), 1)

    def test_lock(self):
        process = subprocess.Popen([sys.executable, str(SCRIPT), str(self.config_path)],
                                   env={**self.env, "FAIL": "hold"}, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, text=True)
        self.addCleanup(self.close_process, process)
        deadline = time.monotonic() + 10
        while not (self.root / "marker").exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertTrue((self.root / "marker").exists())
        failure = self.dest / "last-failure.json"
        failure.write_text('{"reason": "previous failure"}')
        result = self.run_backup()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("another backup is running", result.stderr)
        result = self.run_backup(daily=True)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout + result.stderr, "")
        self.assertEqual(json.loads(failure.read_text())["reason"], "previous failure")
        (self.root / "release").touch()
        _, stderr = process.communicate(timeout=10)
        self.assertEqual(process.returncode, 0, stderr)

    def test_interrupted_capture_keeps_last_copy(self):
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        original = self.copies()[0]
        process = subprocess.Popen([sys.executable, str(SCRIPT), str(self.config_path)],
                                   env={**self.env, "FAIL": "hold"}, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, text=True)
        self.addCleanup(self.close_process, process)
        deadline = time.monotonic() + 10
        while not (self.root / "marker").exists() and time.monotonic() < deadline:
            time.sleep(0.02)
        self.assertTrue((self.root / "marker").exists())
        concurrent = self.run_backup(daily=True)
        self.assertEqual(concurrent.returncode, 0)
        self.assertEqual(concurrent.stdout + concurrent.stderr, "")
        self.assertFalse((self.dest / "last-failure.json").exists())
        process.terminate()
        (self.root / "release").touch()
        stdout, stderr = process.communicate(timeout=10)
        self.assertNotEqual(process.returncode, 0)
        self.assertEqual(self.copies(), [original])
        self.assertIn("interrupted", stderr)
        self.assertNotIn("secret-", stdout + stderr)
        self.assertTrue((self.dest / "last-failure.json").exists())

    def test_retention_boundary_and_partial(self):
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        original = self.copies()[0]
        now = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
        old = now - backup.LIMIT
        stamp = old.strftime(backup.FORMAT)
        manifest_path = original / "manifest.json"
        manifest = json.loads(manifest_path.read_text())
        manifest["started"] = stamp
        manifest_path.write_text(json.dumps(manifest))
        old_copy = original.rename(self.dest / stamp)
        partial = self.dest / ".partial-old"
        partial.mkdir()
        os.utime(partial, (old.timestamp(), old.timestamp()))
        backup.cleanup(self.dest, now - dt.timedelta(microseconds=1))
        self.assertFalse(partial.exists())
        self.assertTrue(old_copy.exists())
        backup.cleanup(self.dest, now)
        self.assertFalse(old_copy.exists())
        self.assertFalse(partial.exists())
        self.assertEqual(self.run_backup().returncode, 0)

    def test_stale_warning_boundary_and_failed_run(self):
        now = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
        self.assertEqual(backup.stale_warning(now - dt.timedelta(days=6, hours=23, minutes=59), now), "")
        self.assertIn("7 days old, deleted in 28 days",
                      backup.stale_warning(now - dt.timedelta(days=7), now))
        self.assertEqual(self.run_backup().returncode, 0)
        original = self.copies()[0]
        stamp = (now - dt.timedelta(days=7)).strftime(backup.FORMAT)
        manifest = json.loads((original / "manifest.json").read_text())
        manifest["started"] = stamp
        (original / "manifest.json").write_text(json.dumps(manifest))
        original.rename(self.dest / stamp)
        result = self.run_backup("dump")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("7 days old, deleted in 28 days", result.stderr)
        self.assertIn("7 days old, deleted in 28 days",
                      json.loads((self.dest / "last-failure.json").read_text())["reason"])
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("last good copy is", result.stdout + result.stderr)

    def test_warning_uses_good_copy_when_newer_copy_is_damaged(self):
        self.assertEqual(self.run_backup().returncode, 0)
        newest = self.copies()[0]
        stamp = (dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=8)).strftime(backup.FORMAT)
        older = self.dest / stamp
        shutil.copytree(newest, older)
        manifest = json.loads((older / "manifest.json").read_text())
        manifest["started"] = stamp
        (older / "manifest.json").write_text(json.dumps(manifest))
        (newest / "database.age").write_bytes(b"damaged")
        result = self.run_backup("dump")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("8 days old, deleted in 27 days", result.stderr)
        shutil.rmtree(older)
        result = self.run_backup("dump")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no good copy remains", result.stderr)

    def test_owned_destination_and_expiry_by_name(self):
        self.dest.mkdir(mode=0o700)
        outside = self.root / "outside"
        outside.mkdir()
        (outside / "keep").write_text("keep")
        now = dt.datetime.now(dt.timezone.utc)
        old = self.dest / (now - backup.LIMIT).strftime(backup.FORMAT)
        old.mkdir()
        (old / "nested").mkdir()
        (old / "nested" / "link").symlink_to(outside, target_is_directory=True)
        result = self.run_backup("dump")
        self.assertIn("destination is not empty", result.stderr)
        self.assertEqual(list(self.dest.iterdir()), [old])
        (self.dest / ".relay-backup").touch()
        link = self.dest / (now - backup.LIMIT - dt.timedelta(days=1)).strftime(backup.FORMAT)
        link.symlink_to(outside, target_is_directory=True)
        result = self.run_backup("dump")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(old.exists())
        self.assertFalse(link.is_symlink())
        self.assertTrue((outside / "keep").exists())

    def test_changed_server_file_is_not_published(self):
        result = self.run_backup("change")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("server files changed", result.stderr)
        self.assertEqual(self.copies(), [])
        self.assertNotIn("secret-", result.stdout + result.stderr)
        self.assertNotIn(hashlib.sha256(b"SETTING=secret-settings\n").hexdigest(), result.stdout + result.stderr)

    def test_warning_after_last_copy_expires(self):
        self.assertEqual(self.run_backup().returncode, 0)
        original = self.copies()[0]
        stamp = (dt.datetime.now(dt.timezone.utc) - backup.LIMIT).strftime(backup.FORMAT)
        original.rename(self.dest / stamp)
        result = self.run_backup("dump")
        self.assertIn("no good copy remains", result.stderr)
        self.assertEqual(self.copies(), [])
        self.assertTrue((self.dest / "last-failure.json").exists())
        self.assertEqual(self.run_backup().returncode, 0)
        self.assertFalse((self.dest / "last-failure.json").exists())

    def test_unreadable_destination_is_reported(self):
        del self.config["destination"]
        self.save_config()
        result = self.run_backup()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("destination", result.stderr)

    def test_expired_copy_goes_even_when_the_new_one_fails(self):
        self.assertEqual(self.run_backup().returncode, 0)
        latest = self.copies()[0]
        stamp = (dt.datetime.now(dt.timezone.utc) - backup.LIMIT).strftime(backup.FORMAT)
        expired = self.dest / stamp
        shutil.copytree(latest, expired)
        manifest = json.loads((expired / "manifest.json").read_text())
        manifest["started"] = stamp
        (expired / "manifest.json").write_text(json.dumps(manifest))
        self.assertEqual(len(self.copies()), 2)
        self.assertNotEqual(self.run_backup("dump").returncode, 0)
        self.assertEqual(self.copies(), [latest])

    def test_new_copy_is_made_when_an_old_one_cannot_be_deleted(self):
        self.assertEqual(self.run_backup().returncode, 0)
        latest = self.copies()[0]
        stamp = (dt.datetime.now(dt.timezone.utc) - backup.LIMIT).strftime(backup.FORMAT)
        stuck = latest.rename(self.dest / stamp)
        manifest = json.loads((stuck / "manifest.json").read_text())
        manifest["started"] = stamp
        (stuck / "manifest.json").write_text(json.dumps(manifest))
        stuck.chmod(0o500)
        other = self.dest / (dt.datetime.now(dt.timezone.utc) - backup.LIMIT - dt.timedelta(days=1)).strftime(backup.FORMAT)
        other.mkdir()
        self.addCleanup(stuck.chmod, 0o700)
        result = self.run_backup()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(len([c for c in self.copies() if c != stuck]), 1)
        self.assertFalse(other.exists())

    def test_failed_run_warns_also_when_an_old_copy_cannot_be_deleted(self):
        self.assertEqual(self.run_backup().returncode, 0)
        copy = self.copies()[0]
        stamp = (dt.datetime.now(dt.timezone.utc) - dt.timedelta(days=8)).strftime(backup.FORMAT)
        manifest = json.loads((copy / "manifest.json").read_text())
        manifest["started"] = stamp
        (copy / "manifest.json").write_text(json.dumps(manifest))
        copy.rename(self.dest / stamp)
        stuck = self.dest / (dt.datetime.now(dt.timezone.utc) - backup.LIMIT).strftime(backup.FORMAT)
        stuck.mkdir()
        (stuck / "x").touch()
        stuck.chmod(0o500)
        self.addCleanup(stuck.chmod, 0o700)
        result = self.run_backup("dump")
        self.assertIn("retention cleanup failed; last good copy is 8 days old, deleted in 27 days", result.stderr)

    def test_copy_looked_at_in_finder_stays_good_and_expires(self):
        self.assertEqual(self.run_backup().returncode, 0)
        copy = self.copies()[0]
        (copy / backup.FINDER).write_text("x")
        self.assertEqual(self.copies(), [copy])
        backup.cleanup(self.dest, dt.datetime.now(dt.timezone.utc) + backup.LIMIT)
        self.assertFalse(copy.exists())

    def test_partial_cleanup_after_failure(self):
        self.dest.mkdir(mode=0o700)
        (self.dest / ".relay-backup").touch()
        (self.dest / ".partial-recent").mkdir()
        self.assertNotEqual(self.run_backup("dump").returncode, 0)
        self.assertEqual(list(self.dest.glob(".partial-*")), [])

    def test_file_changed_only_while_it_is_read_is_not_published(self):
        real_cat = shutil.which("cat")
        (self.bin / "cat").unlink()
        self.program("cat", f'''#!/bin/sh
if [ "$2" = "$SETTINGS" ]; then
    printf SETTING=changed > "$SETTINGS"; "{real_cat}" "$@"; printf 'SETTING=secret-settings\\n' > "$SETTINGS"
else exec "{real_cat}" "$@"; fi
''')
        result = self.run_backup()
        self.assertIn("server files changed during capture", result.stderr)
        self.assertEqual(self.copies(), [])
        self.assertEqual(self.settings.read_text(), "SETTING=secret-settings\n")

    def test_server_never_gets_a_readable_copy(self):
        temporary = self.root / "server tmp"
        temporary.mkdir()
        self.env.update(TMPDIR=str(temporary), SEEN=str(self.root / "seen"))
        age = self.bin / "age"
        age.write_text(age.read_text().replace("data=$(cat)", '''data=$(cat)
for f in "$TMPDIR"/relay-backup.*/*; do if [ -p "$f" ]; then echo pipe; else echo file; fi >> "$SEEN"; done'''))
        self.assertEqual(self.run_backup().returncode, 0)
        self.assertEqual(set((self.root / "seen").read_text().split()), {"pipe"})
        self.assertEqual(list(temporary.iterdir()), [])

    def test_start_time_is_taken_after_lock(self):
        locked = []
        real_flock = backup.fcntl.flock
        real_datetime = dt.datetime
        def lock(fd, flags):
            real_flock(fd, flags)
            locked.append(True)
        class Clock(real_datetime):
            @classmethod
            def now(cls, tz=None):
                self.assertTrue(locked)
                return real_datetime.now(tz)
        with mock.patch.object(backup.fcntl, "flock", side_effect=lock), \
             mock.patch.object(backup.dt, "datetime", Clock), \
             mock.patch.object(backup, "capture", return_value="stamp"), \
             mock.patch.object(backup.signal, "signal"), mock.patch.object(backup.os, "umask"), \
             mock.patch.object(sys, "argv", [str(SCRIPT), str(self.config_path)]):
            self.assertEqual(backup.main(), 0)

    def test_refuses_enabled_features_and_token_keys_before_dump(self):
        cases = [
            (" export RELAY_MATCHING = 'true' # enabled\n", "ordinary"),
            ('RELAY_DELETION_ON_OWNER_ONLY_SERVER="true"\n', "ordinary"),
            ("OTHER=x; RELAY_MATCHING=true\n", "ordinary"),
            ("RELAY_MATCHING=false; RELAY_MATCHING=true\n", "ordinary"),
            ("RELAY_MATCHING=$(echo true)\n", "ordinary"),
            ("export RELAY_MATCH\\\nING=true\n", "ordinary"),
            ("OTHER=x \\\nRELAY_MATCHING=false\n", "ordinary"),
            ("export RELAY_DELETION_ON_''OWNER_ONLY_SERVER=true\n", "ordinary"),
            ("eval \"$OTHER\"\n", "ordinary"),
            (f"RELAY_TOKEN_KEYS_FILE={self.tokens}\n", "ordinary"),
            ("RELAY_MATCHING=false\n", json.dumps({"active_kid": "x", "keys": [{"kid": "x", "secret": "x"}]})),
        ]
        for settings, content in cases:
            with self.subTest(settings=settings):
                self.settings.write_text(settings)
                self.tokens.write_text(content)
                result = self.run_backup()
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("settings enable matching or deletion", result.stderr)
                self.assertEqual(self.copies(), [])
        self.settings.write_text("# RELAY_MATCHING=true\nURL=a://b?c=d&e=$f;g\nRELAY_MATCHING_OTHER=x\nexport RELAY_MATCHING = 'false' # off\nRELAY_DELETION_ON_OWNER_ONLY_SERVER=\"false\"\n")
        self.tokens.write_text("ordinary")
        self.assertEqual(self.run_backup().returncode, 0)

    def test_roles_are_compared_before_and_after(self):
        original = self.bin / "pg_dump"
        original.write_text(original.read_text().replace("printf dump", "printf dump; : > \"$ROLE_CHANGED\""))
        psql = self.bin / "psql"
        psql.write_text(psql.read_text().replace("printf '%s' \"$INVENTORY\"", "if [ -f \"$ROLE_CHANGED\" ]; then printf '%s' \"$CHANGED_INVENTORY\"; else printf '%s' \"$INVENTORY\"; fi"))
        self.env["ROLE_CHANGED"] = str(self.root / "role_changed")
        for key, value in (("roles", [{"rolname": "relay", "rolcanlogin": True}]),
                           ("memberships", [{"roleid": "relay", "member": "other"}]), ("role_settings", "other")):
            with self.subTest(key=key):
                (self.root / "role_changed").unlink(missing_ok=True)
                self.env["CHANGED_INVENTORY"] = json.dumps({**json.loads(self.env["INVENTORY"]), key: value})
                result = self.run_backup()
                self.assertIn("database inventory changed", result.stderr)
                self.assertEqual(self.copies(), [])

    def test_ssh_timeout_options_and_banner(self):
        self.program("ssh", (self.bin / "ssh").read_text().replace("exec /bin/sh", "printf 'login banner\\n' >&2\nexec /bin/sh"))
        result = self.run_backup()
        self.assertEqual(result.returncode, 0, result.stderr)
        with mock.patch.object(backup.subprocess, "run", side_effect=subprocess.TimeoutExpired("ssh", 1)) as run:
            with self.assertRaisesRegex(backup.Failure, "timed out"):
                backup.ssh(self.config, "true")
        self.assertEqual(run.call_args.kwargs["timeout"], 3600)
        args = run.call_args.args[0]
        self.assertIn("ConnectTimeout=30", args)
        self.assertIn("ServerAliveInterval=30", args)
        self.assertIn("ServerAliveCountMax=3", args)

    def test_existing_target_is_not_replaced(self):
        self.dest.mkdir(mode=0o700)
        (self.dest / ".relay-backup").touch()
        started = dt.datetime.now(dt.timezone.utc).replace(microsecond=0)
        target = self.dest / started.strftime(backup.FORMAT)
        target.mkdir()
        (target / "keep").write_text("keep")
        sums = {name: hashlib.sha256(Path(path).read_bytes()).hexdigest()
                for name, path in self.config["files"].items()}
        payload = backup.HEADER + b"data"
        calls = iter([None, None, "settings", "second"])
        def transfer(config, script, output):
            index = next(calls)
            output.write(payload)
            checksum = hashlib.sha256(payload).hexdigest().encode() + b"  -"
            source = b""
            if index is not None:
                source = b"RELAY_SOURCE " + sums[index].encode() + b"  -\n"
            return source + b"RELAY_CHECKSUM " + checksum + b"\n"
        with mock.patch.object(backup, "check_files", return_value=sums), \
             mock.patch.object(backup, "inventory", return_value={}), mock.patch.object(backup, "ssh", side_effect=transfer):
            with self.assertRaisesRegex(backup.Failure, "already exists"):
                backup.capture(self.config, self.dest, started)
        self.assertEqual((target / "keep").read_text(), "keep")


@unittest.skipUnless(shutil.which("podman") and shutil.which("age") and shutil.which("age-keygen"),
                     "requires podman, age and age-keygen")
class RealPostgresTest(BackupFixture, unittest.TestCase):

    def test_real_encrypted_dump(self):
        if subprocess.run(["podman", "image", "exists", isolated_stack.PG_IMAGE], capture_output=True).returncode:
            self.skipTest("PostgreSQL image is not available locally")
        identity = self.root / "identity"
        subprocess.run(["age-keygen", "-o", str(identity)], check=True, capture_output=True)
        recipient = subprocess.run(["age-keygen", "-y", str(identity)], check=True,
                                   capture_output=True, text=True).stdout.strip()
        stack = isolated_stack.Stack("backup", work_dir=str(self.root))
        self.addCleanup(stack.close)
        container = stack._run_container(stack.pg, ["-e", "POSTGRES_USER=relay", "-e", "POSTGRES_PASSWORD",
                    "-e", "POSTGRES_DB=relay", "-e", "PGDATA=/pgdata", "--image-volume=ignore",
                    isolated_stack.PG_IMAGE], env={"POSTGRES_PASSWORD": stack.db_password})
        deadline = time.monotonic() + 40
        while subprocess.run(["podman", "exec", container, "pg_isready", "-h", "127.0.0.1", "-U", "relay"],
                             capture_output=True).returncode:
            if time.monotonic() > deadline:
                self.fail("throwaway PostgreSQL did not start")
            time.sleep(0.2)
        subprocess.run(["podman", "exec", container, "psql", "-h", "127.0.0.1", "-U", "relay", "-v", "ON_ERROR_STOP=1",
                        "-c", "ALTER DATABASE relay SET statement_timeout = '5min'",
                        "-c", "REVOKE CONNECT ON DATABASE relay FROM PUBLIC"], check=True, capture_output=True)
        (self.bin / "age").unlink()
        self.env["PATH"] += os.pathsep + os.environ.get("PATH", "")
        self.config.update({"recipient": recipient, "database": "relay", "pg_host": "/var/run/postgresql",
                            "pg_user": "relay", "pg_prefix": ["podman", "exec", "-i", container]})
        self.save_config()
        result = self.run_backup(timeout=90)
        self.assertEqual(result.returncode, 0, result.stderr)
        ciphertext = self.copies()[0] / "database.age"
        dump = subprocess.run(["age", "-d", "-i", str(identity), str(ciphertext)],
                              check=True, capture_output=True).stdout
        listing = subprocess.run(["podman", "exec", "-i", container, "pg_restore", "-l", "-C"],
                                 input=dump, capture_output=True)
        self.assertEqual(listing.returncode, 0)
        self.assertIn(b"Archive created", listing.stdout)
        # The archive holds the database's own settings and rights; pg_restore lists and applies them only with -C.
        self.assertIn(b"DATABASE PROPERTIES - relay", listing.stdout)
        self.assertIn(b"ACL - DATABASE relay", listing.stdout)


if __name__ == "__main__":
    unittest.main()
