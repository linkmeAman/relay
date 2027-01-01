#!/usr/bin/env python3
"""Offline tests for daily scheduling and status (ADR-082)."""

import contextlib
import datetime as dt
import fcntl
import importlib.util
import io
import json
import os
from pathlib import Path
import plistlib
import shlex
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("backup_server", HERE / "backup-server.py")
backup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(backup)
spec = importlib.util.spec_from_file_location("backup_status", HERE / "backup-status.py")
status = importlib.util.module_from_spec(spec)
spec.loader.exec_module(status)
REAL_DATETIME = dt.datetime


class StatusTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.dest = self.root / "copies"
        self.dest.mkdir(mode=0o700)
        (self.dest / ".relay-backup").touch(mode=0o600)
        self.key = self.root / "key"
        self.key.touch(mode=0o600)
        self.config = self.root / "config.json"
        self.config.write_text(json.dumps({**backup.EXAMPLE, "destination": str(self.dest),
                                           "ssh_key": str(self.key), "host_keys": str(self.key)}))
        self.config.chmod(0o600)
        old_tz = os.environ.get("TZ")
        def restore_tz():
            if old_tz is None:
                os.environ.pop("TZ", None)
            else:
                os.environ["TZ"] = old_tz
            time.tzset()
        self.addCleanup(restore_tz)
        os.environ["TZ"] = "EST5EDT,M3.2.0/2,M11.1.0/2"
        time.tzset()

    def copy(self, start):
        stamp = REAL_DATETIME.fromisoformat(start).strftime(backup.FORMAT)
        path = self.dest / stamp
        path.mkdir()
        items = {}
        for name in ("database.age", "globals.age", "settings.age"):
            (path / name).write_bytes(backup.HEADER + b"ciphertext")
            items[name] = backup.digest(path / name)
        (path / "manifest.json").write_text(json.dumps({"started": stamp, "items": items}))
        return path

    def at(self, current):
        now = REAL_DATETIME.fromisoformat(current)
        class FixedDatetime(REAL_DATETIME):
            @classmethod
            def now(cls, tz=None):
                return now
        return mock.patch.object(dt, "datetime", FixedDatetime)

    def report(self, current):
        output = io.StringIO()
        with (self.at(current), mock.patch.object(sys, "argv", ["backup-status.py", str(self.config)]),
              contextlib.redirect_stdout(output)):
            result = status.main()
        return result, output.getvalue()

    def test_nothing_ever_ran_and_unreadable_config(self):
        now = "2027-01-01T08:01:00+00:00"
        result, message = self.report(now)
        self.assertEqual(result, 1)
        self.assertIn("No good backup found. Today's copy is missing.", message)
        self.config.unlink()
        self.assertEqual(self.report(now)[0], 1)

    def test_yesterday_and_damaged_today(self):
        self.copy("2026-12-31T15:00:00+00:00")
        now = "2027-01-01T16:00:00+00:00"
        self.assertEqual(self.report(now)[0], 1)
        damaged = self.copy("2027-01-01T08:00:00+00:00")
        (damaged / "globals.age").write_bytes(b"damaged")
        result, message = self.report(now)
        self.assertEqual(result, 1)
        self.assertIn("started 2026-12-31 15:00:00 UTC", message)
        self.assertIn("Today's copy is missing", message)

    def test_status_and_daily_agree_across_scheduled_days(self):
        cases = [
            ("2027-01-01T15:00:00+00:00", "2027-01-02T08:00:00+00:00", False),  # 10:00 to 3:00
            ("2027-01-01T08:00:00+00:00", "2027-01-01T16:00:00+00:00", True),  # 3:00 to 11:00
            ("2027-01-01T07:00:00+00:00", "2027-01-01T07:30:00+00:00", True),  # wake at 2:00
            ("2027-01-01T07:00:00+00:00", "2027-01-01T08:00:00+00:00", False),  # then 3:00
            ("2027-03-13T15:00:00+00:00", "2027-03-14T07:00:00+00:00", False),  # spring
            ("2027-11-06T14:00:00+00:00", "2027-11-07T08:00:00+00:00", False),  # fall
            ("2027-03-14T07:00:00+00:00", "2027-03-14T15:00:00+00:00", True),
            ("2027-11-07T08:00:00+00:00", "2027-11-07T16:00:00+00:00", True),
            ("2027-01-01T16:01:00+00:00", "2027-01-01T16:00:00+00:00", False),
        ]
        for previous, current, good in cases:
            with self.subTest(previous=previous, current=current):
                path = self.copy(previous)
                result, message = self.report(current)
                self.assertEqual(result, 0 if good else 1)
                self.assertIn("Good." if good else "Today's copy is missing.", message)
                with (self.at(current), mock.patch.object(sys, "argv", ["backup-server.py", "--daily", str(self.config)]),
                      mock.patch.object(backup, "capture", return_value="test") as capture,
                      contextlib.redirect_stdout(io.StringIO())):
                    self.assertEqual(backup.main(), 0)
                    self.assertEqual(capture.called, not good)
                for item in path.iterdir():
                    item.unlink()
                path.rmdir()

    def test_daily_retries_cleanup_without_recapturing_a_good_copy(self):
        now = "2027-01-01T16:00:00+00:00"
        self.copy("2027-01-01T08:00:00+00:00")
        latest = REAL_DATETIME.fromisoformat("2027-01-01T08:00:00+00:00")
        with (self.at(now), mock.patch.object(sys, "argv", ["backup-server.py", "--daily", str(self.config)]),
              mock.patch.object(backup, "cleanup", side_effect=[OSError("cleanup"), latest]) as cleanup,
              mock.patch.object(backup, "capture") as capture, contextlib.redirect_stdout(io.StringIO())):
            self.assertEqual(backup.main(), 0)
            self.assertEqual(cleanup.call_count, 2)
            capture.assert_not_called()

    def test_copy_crossing_three_is_followed_by_new_day_copy(self):
        starts = []
        def capture(config, destination, started):
            starts.append(started)
            with self.at("2027-01-01T08:01:00+00:00" if len(starts) == 1 else "2027-01-01T09:01:00+00:00"):
                self.copy(started.isoformat())
            return started.strftime(backup.FORMAT)
        with (mock.patch.object(sys, "argv", ["backup-server.py", "--daily", str(self.config)]),
              mock.patch.object(backup, "capture", side_effect=capture),
              contextlib.redirect_stdout(io.StringIO())):
            with self.at("2027-01-01T07:59:00+00:00"):
                self.assertEqual(backup.main(), 0)
            # The first capture completes after 3:00; the next hourly start is 4:00.
            with self.at("2027-01-01T09:00:00+00:00"):
                self.assertEqual(backup.main(), 0)
        self.assertEqual([start.strftime(backup.FORMAT) for start in starts],
                         ["20270101T075900Z", "20270101T090000Z"])

    def test_status_rejects_relative_destination(self):
        self.copy("2027-01-01T08:00:00+00:00")
        config = json.loads(self.config.read_text())
        config["destination"] = os.path.relpath(self.dest)
        self.config.write_text(json.dumps(config))
        result, message = self.report("2027-01-01T16:00:00+00:00")
        self.assertEqual(result, 1)
        self.assertIn("No good backup found", message)

    def test_daily_rejects_relative_key_even_with_good_copy(self):
        self.copy("2027-01-01T08:00:00+00:00")
        for field in ("ssh_key", "host_keys"):
            with self.subTest(field=field):
                config = json.loads(self.config.read_text())
                original = config[field]
                config[field] = "relative/path"
                self.config.write_text(json.dumps(config))
                errors = io.StringIO()
                with (self.at("2027-01-01T16:00:00+00:00"),
                      mock.patch.object(sys, "argv", ["backup-server.py", "--daily", str(self.config)]),
                      contextlib.redirect_stderr(errors)):
                    self.assertEqual(backup.main(), 1)
                self.assertIn(f"FAIL {field} must be an absolute local path", errors.getvalue())
                config[field] = original
                self.config.write_text(json.dumps(config))

    def test_failure_is_only_a_hint_and_survives_success(self):
        now = "2027-01-01T16:00:00+00:00"
        self.copy("2027-01-01T08:00:00+00:00")
        failure = self.dest / "last-failure.json"
        self.assertEqual(self.report(now)[0], 0)
        failure.write_text("{")
        self.assertEqual(self.report(now)[0], 0)
        backup.write_json(failure, {"started": "20270101T150000Z", "reason": "transfer failed"})
        result, message = self.report(now)
        self.assertEqual(result, 0)
        self.assertIn("transfer failed", message)
        with (self.at(now), mock.patch.object(sys, "argv", ["backup-server.py", "--daily", str(self.config)]),
              mock.patch.object(backup, "capture") as capture, contextlib.redirect_stdout(io.StringIO())):
            self.assertEqual(backup.main(), 0)
            capture.assert_not_called()
        with (self.at(now), mock.patch.object(sys, "argv", ["backup-server.py", str(self.config)]),
              mock.patch.object(backup, "capture", return_value="test"), contextlib.redirect_stdout(io.StringIO())):
            self.assertEqual(backup.main(), 0)
        self.assertFalse(failure.exists())
        self.assertIn("transfer failed", self.report(now)[1])

    def test_newest_copy_skips_damaged(self):
        older = self.copy("2027-01-01T08:00:00+00:00")
        newest = self.copy("2027-01-01T09:00:00+00:00")
        (newest / "database.age").write_bytes(b"damaged")
        self.assertEqual(backup.newest_copy(self.dest).strftime(backup.FORMAT), older.name)

    def test_status_while_backup_locked(self):
        self.copy("2027-01-01T08:00:00+00:00")
        with (self.dest / ".lock").open("w") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.assertEqual(self.report("2027-01-01T16:00:00+00:00")[0], 0)

    def test_newest_copy_stops_after_first_good(self):
        older = self.copy("2027-01-01T08:00:00+00:00")
        newest = self.copy("2027-01-01T09:00:00+00:00")
        damaged = self.copy("2027-01-01T10:00:00+00:00")
        (damaged / "globals.age").write_bytes(b"damaged")
        with mock.patch.object(backup, "good_copy", wraps=backup.good_copy) as check:
            self.assertEqual(backup.newest_copy(self.dest).strftime(backup.FORMAT), newest.name)
        self.assertEqual([call.args[0] for call in check.call_args_list], [damaged, newest])
        self.assertTrue(older.exists())

    def test_plist(self):
        with (HERE / "relay-backup.plist").open("rb") as stream:
            job = plistlib.load(stream)
        self.assertTrue(job["RunAtLoad"])
        self.assertEqual(job["StartCalendarInterval"], {"Minute": 0})
        self.assertEqual(job["ProgramArguments"], ["/usr/bin/python3", "RELAY_REPOSITORY_PATH/scripts/backup-server.py", "--daily"])

        runbook = (HERE.parent / "docs/runbooks/server-backup-restore.md").read_text()
        line = next(line for line in runbook.splitlines() if line.startswith("mkdir -p ~/Library/LaunchAgents &&"))
        command = shlex.split(line.split(" && ")[1])
        output = self.root / "installed.plist"
        subprocess.run([sys.executable, *command[1:-1], str(output)], cwd=HERE.parent, check=True)
        with output.open("rb") as stream:
            installed = plistlib.load(stream)
        self.assertEqual(installed["ProgramArguments"], [sys.executable, str(HERE / "backup-server.py"), "--daily"])
        self.assertEqual(installed["StartCalendarInterval"], {"Minute": 0})


if __name__ == "__main__":
    unittest.main()
