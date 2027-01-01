#!/usr/bin/env python3
"""ADR-082 restore checks. Container checks need locally available images and binaries."""
import datetime as dt
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
import urllib.error
import urllib.parse
import urllib.request
import uuid

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).parent))
spec = importlib.util.spec_from_file_location("restore", Path(__file__).with_name("restore-server.py"))
restore = importlib.util.module_from_spec(spec)
spec.loader.exec_module(restore)


class RefusalTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.identity = self.root / "identity"
        self.identity.write_text("test")
        self.identity.chmod(0o600)
        self.record = self.root / "last-restore.json"
        restore.backup.write_json(self.record, {"counter": 0})
        self.now = dt.datetime.now(dt.timezone.utc)

    def test_counter_clock_history_and_range(self):
        with self.assertRaises(restore.Failure):
            restore.next_counter(self.record, self.now, self.now - dt.timedelta(seconds=1))
        self.record.write_text("bad")
        with self.assertRaises(restore.Failure):
            restore.next_counter(self.record, self.now, self.now)
        restore.backup.write_json(self.record, {"counter": restore.LIMIT - 1})
        with self.assertRaises(restore.Failure):
            restore.next_counter(self.record, self.now, self.now)
        restore.backup.write_json(self.record, {"counter": int(self.now.timestamp() * 1e6)})
        value = restore.next_counter(self.record, self.now, self.now)
        self.assertGreaterEqual(value, int(self.now.timestamp() * 1e6) + 1_000_000_000)

    def test_damaged_copy_and_private_identity(self):
        copy = self.root / self.now.strftime(restore.backup.FORMAT)
        copy.mkdir()
        with self.assertRaises(restore.Failure):
            restore.restore(copy, self.identity, self.root / "settings")
        self.identity.chmod(0o644)
        with mock.patch.object(restore.backup, "good_copy", return_value=self.now):
            with self.assertRaises(restore.Failure):
                restore.restore(copy, self.identity, self.root / "settings")

    def test_missing_and_corrupt_copy_items(self):
        stamp = self.now.strftime(restore.backup.FORMAT)
        copy = self.root / stamp
        copy.mkdir()
        names = ("database.age", "globals.age", "settings.age")
        for name in names:
            (copy / name).write_bytes(restore.backup.HEADER + b"fixture")
        restore.backup.write_json(copy / "manifest.json", {"started": stamp,
            "items": {name: restore.backup.digest(copy / name) for name in names}})
        self.assertIsNotNone(restore.backup.good_copy(copy))
        for name in names:
            item = copy / name
            original = item.read_bytes()
            for content in (None, restore.backup.HEADER + b"changed"):
                if content is None:
                    item.unlink()
                else:
                    item.write_bytes(content)
                with self.assertRaises(restore.Failure):
                    restore.restore(copy, self.identity, self.root / "settings")
            item.write_bytes(original)

    def test_nonempty_and_wrong_major_refused_before_settings(self):
        copy = self.root / self.now.strftime(restore.backup.FORMAT)
        copy.mkdir()
        (copy / "manifest.json").write_text(json.dumps({
            "items": {"settings.age": {}, "globals.age": {}, "database.age": {}},
            "inventory": {"version": "17.1", "extensions": {"plpgsql": "1"}, "tablespaces": 0}}))
        settings = self.root / "settings"
        with mock.patch.object(restore.backup, "good_copy", return_value=self.now):
            for answers in (["160000"], ["170000", "f"]):
                with self.subTest(answers=answers), mock.patch.object(restore, "scalar", side_effect=answers):
                    with self.assertRaises(restore.Failure):
                        restore.restore(copy, self.identity, settings)
                    self.assertFalse(settings.exists())

    def test_existing_settings_are_never_overwritten(self):
        copy = self.root / self.now.strftime(restore.backup.FORMAT)
        copy.mkdir()
        (copy / "manifest.json").write_text(json.dumps({
            "items": {"settings.age": {}, "globals.age": {}, "database.age": {}},
            "inventory": {"version": "17", "extensions": {"plpgsql": "1"}, "tablespaces": 0}}))
        settings = self.root / "settings"
        settings.write_text("untouched")
        with mock.patch.object(restore.backup, "good_copy", return_value=self.now), \
             mock.patch.object(restore, "scalar", side_effect=["170000", "t", "relay", "0", "t", "t"]):
            with self.assertRaises(FileExistsError):
                restore.restore(copy, self.identity, settings)
        self.assertEqual(settings.read_text(), "untouched")

    def stand_in_copy(self, version="17.1", further=()):
        stamp = self.now.strftime(restore.backup.FORMAT)
        copy = self.root / stamp
        copy.mkdir()
        names = ["database.age", "globals.age", "settings.age", *(name + ".age" for name in further)]
        for name in names:
            (copy / name).write_bytes(restore.backup.HEADER + name.encode())
        restore.backup.write_json(copy / "manifest.json", {"started": stamp,
            "items": {name: restore.backup.digest(copy / name) for name in names},
            "inventory": {"version": version, "extensions": {"plpgsql": "1"}, "tablespaces": 0}})
        return copy

    def stand_ins(self, **pipe_age):
        """An `age` that returns its input, and a database that is empty and takes everything."""
        fake = self.root / "bin"
        fake.mkdir()
        age = fake / "age"
        age.write_text("#!/bin/sh\ncat \"$4\"\n")
        age.chmod(0o700)
        for patch in (mock.patch.dict(os.environ, {"PATH": str(fake) + os.pathsep + os.environ.get("PATH", "")}),
                      mock.patch.object(restore, "scalar",
                                        side_effect=lambda _, sql: "170000" if sql.startswith("SHOW") else
                                        "relay" if sql == "SELECT current_database()" else
                                        "0" if sql.startswith("SELECT count") else "t"),
                      mock.patch.object(restore, "pipe_age", **pipe_age), mock.patch.object(restore, "reset")):
            patch.start()
            self.addCleanup(patch.stop)

    def test_further_files_are_restored_next_to_the_settings(self):
        copy = self.stand_in_copy(further=("mail-key", "extra"))
        self.stand_ins()
        out = self.root / "out"
        out.mkdir()
        restore.restore(copy, self.identity, out / "relay.env")
        self.assertEqual({path.name: path.read_bytes() for path in out.iterdir()},
                         {name: restore.backup.HEADER + item for name, item in (
                             ("relay.env", b"settings.age"), ("relay.env.extra", b"extra.age"),
                             ("relay.env.mail-key", b"mail-key.age"))})
        self.assertEqual({path.stat().st_mode & 0o777 for path in out.iterdir()}, {0o600})

    def test_failed_restore_removes_further_files_too(self):
        copy = self.stand_in_copy(further=("extra",))
        out = self.root / "out"
        out.mkdir()
        present = []

        def fail(*_):
            present.extend(sorted(path.name for path in out.iterdir()))
            raise restore.Failure("fixture")

        self.stand_ins(side_effect=fail)
        with self.assertRaisesRegex(restore.Failure, "fixture"):
            restore.restore(copy, self.identity, out / "relay.env")
        self.assertEqual(present, ["relay.env", "relay.env.extra"])
        self.assertEqual(list(out.iterdir()), [])

    def test_existing_further_file_is_never_overwritten(self):
        copy = self.stand_in_copy(further=("extra", "other"))
        self.stand_ins()
        out = self.root / "out"
        out.mkdir()
        (out / "relay.env.other").write_text("untouched")
        with self.assertRaises(FileExistsError):
            restore.restore(copy, self.identity, out / "relay.env")
        restore.pipe_age.assert_not_called()
        self.assertEqual([path.name for path in out.iterdir()], ["relay.env.other"])
        self.assertEqual((out / "relay.env.other").read_text(), "untouched")

    def test_unsafe_further_name_is_refused(self):
        copy = self.stand_in_copy()
        manifest = json.loads((copy / "manifest.json").read_text())
        for name in ("../outside.age", "a/b.age", "UPPER.age", "plain"):
            with self.subTest(name=name):
                restore.backup.write_json(copy / "manifest.json",
                                          {**manifest, "items": {**manifest["items"], name: {}}})
                with mock.patch.object(restore.backup, "good_copy", return_value=self.now):
                    with self.assertRaisesRegex(restore.Failure, "unsupported items"):
                        restore.restore(copy, self.identity, self.root / "settings")

    def drill(self, copy):
        with mock.patch.object(sys, "argv", ["restore-server.py", str(copy), str(self.identity), "--drill"]), \
             mock.patch("sys.stdout", new_callable=io.StringIO) as output, \
             mock.patch.object(restore.isolated_stack, "Stack") as stack, \
             mock.patch.object(restore.signal, "signal"), mock.patch.object(restore.os, "umask"):
            stack.return_value.__enter__.return_value.pg = "fixture"
            try:
                restore.main()
            finally:
                self.started = stack.called
        return output.getvalue()

    def test_drill_takes_a_copy_with_further_files(self):
        copy = self.stand_in_copy(further=("extra",))
        self.stand_ins()
        self.assertIn("Recovery point: ", self.drill(copy))
        self.assertTrue(self.started)

    def test_drill_refuses_another_major_version_before_it_starts_anything(self):
        copy = self.stand_in_copy(version="16.4")
        with self.assertRaisesRegex(restore.Failure, "needs a copy from PostgreSQL 17 and this one is from 16; "
                                    ".*without --drill into an empty, isolated PostgreSQL 16"):
            self.drill(copy)
        self.assertFalse(self.started)

    def test_command_reports_database_settings_and_privileges_need_reapplying(self):
        args = ["restore-server.py", str(self.root / "copy"), str(self.identity), str(self.root / "settings")]
        with mock.patch.object(sys, "argv", args), mock.patch("sys.stdout", new_callable=io.StringIO) as output, \
             mock.patch.object(restore, "restore", return_value=self.now), mock.patch.object(restore.signal, "signal"), \
             mock.patch.object(restore.os, "umask"):
            restore.main()
        self.assertIn("Database-level settings and privileges, including CONNECT grants, are not restored", output.getvalue())
        self.assertIn("reapply and verify them before opening service", output.getvalue())

    def test_failed_reset_closes_process_streams(self):
        process = mock.MagicMock()
        process.stdout.readline.return_value = ""
        process.poll.return_value = 1
        with mock.patch.object(restore.subprocess, "Popen", return_value=process):
            with self.assertRaises(restore.Failure):
                restore.reset([], self.record, 1)
        process.stdin.close.assert_called_once()
        process.stdout.close.assert_called_once()

    def test_pipeline_rejects_failed_decryption_and_non_role_global_errors(self):
        fake = self.root / "bin"
        fake.mkdir()
        age = fake / "age"
        age.write_text("#!/bin/sh\ncat \"$4\"\nexit \"${AGE_STATUS:-0}\"\n")
        age.chmod(0o700)
        source = self.root / "item"
        source.write_bytes(b"data")
        target = self.root / "target"
        target.write_text("#!/bin/sh\ncat >/dev/null\nprintf '%s' \"$DIAGNOSTIC\" >&2\n")
        target.chmod(0o700)
        env = {"PATH": str(fake) + os.pathsep + os.environ.get("PATH", "")}
        with mock.patch.dict(os.environ, env):
            restore.pipe_age(self.identity, source, [str(target)], True)
            with mock.patch.dict(os.environ, {"AGE_STATUS": "1"}):
                with self.assertRaises(restore.Failure):
                    restore.pipe_age(self.identity, source, [str(target)], True)
            with mock.patch.dict(os.environ, {"DIAGNOSTIC": 'psql:<stdin>:3: ERROR:  42710: role "r" already exists\n'}):
                restore.pipe_age(self.identity, source, [str(target)], True)
            with mock.patch.dict(os.environ, {"DIAGNOSTIC": 'ERROR:  42710: role "r" already exists\nLOCATION:  CreateRole, user.c:123\n'}):
                restore.pipe_age(self.identity, source, [str(target)], True)
            with mock.patch.dict(os.environ, {"DIAGNOSTIC": 'ERROR:  42710: object "private" already exists\n'}):
                with self.assertRaises(restore.Failure) as error:
                    restore.pipe_age(self.identity, source, [str(target)], True)
                self.assertNotIn("private", str(error.exception))
            with mock.patch.dict(os.environ, {"DIAGNOSTIC": 'psql:<stdin>:3: ERROR:  42501: permission denied\n'}):
                with self.assertRaisesRegex(restore.Failure, "SQLSTATE 42501"):
                    restore.pipe_age(self.identity, source, [str(target)], True)


BINARY = os.environ.get("RELAY_SERVER_BINARY")


@unittest.skipUnless(shutil.which("podman") and shutil.which("age") and shutil.which("age-keygen")
                     and BINARY and Path(BINARY).is_file(), "requires podman, age, age-keygen and RELAY_SERVER_BINARY")
class RealRestoreSupport:
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.identity = self.root / "identity"
        subprocess.run(["age-keygen", "-o", str(self.identity)], check=True, capture_output=True)
        self.recipient = subprocess.run(["age-keygen", "-y", str(self.identity)], check=True,
                                        capture_output=True, text=True).stdout.strip()
        self.source = restore.isolated_stack.Stack("restore-source")
        self.source.__enter__()
        self.addCleanup(self.source.close)
        self.source.migrate(BINARY)

    def stack(self):
        stack = restore.isolated_stack.Stack("restore-target")
        stack.__enter__()
        self.addCleanup(stack.close)
        return stack

    def encrypted(self, item, data):
        subprocess.run(["age", "-r", self.recipient, "-o", str(item)], input=data,
                       check=True, capture_output=True)

    def copy(self):
        stamp = dt.datetime.now(dt.timezone.utc).strftime(restore.backup.FORMAT)
        folder = self.root / stamp
        folder.mkdir()
        for name, cmd in (("database.age", ["pg_dump", "-U", "relay", "-d", "relay", "-Fc"]),
                          ("globals.age", ["pg_dumpall", "-U", "relay", "--globals-only", "--no-role-passwords"])):
            data = subprocess.run(["podman", "exec", self.source.pg, *cmd], check=True,
                                  capture_output=True).stdout
            self.encrypted(folder / name, data)
        self.encrypted(folder / "settings.age", b"fixture settings\n")
        restore.backup.write_json(folder / "manifest.json", {
            "started": stamp, "server_release": "fixture",
            "inventory": {"version": "17", "extensions": {"plpgsql": "1"}, "tablespaces": 0},
            "items": {name: restore.backup.digest(folder / name) for name in
                      ("database.age", "globals.age", "settings.age")}})
        restore.backup.write_json(self.root / "last-restore.json", {"counter": 0})
        self.source.close()
        return folder

    def real_copy(self):
        bin_dir = self.root / "bin"
        bin_dir.mkdir()
        ssh = bin_dir / "ssh"
        ssh.write_text('#!/bin/sh\nfor last do :; done\nexec /bin/sh -c "$last"\n')
        ssh.chmod(0o700)
        checksum = bin_dir / "sha256sum"
        checksum.write_text(f'#!{sys.executable}\nimport hashlib, sys\n'
                            'print(hashlib.sha256(sys.stdin.buffer.read()).hexdigest() + "  -")\n')
        checksum.chmod(0o700)
        key = self.root / "ssh-key"
        hosts = self.root / "known-hosts"
        settings = self.root / "source-settings"
        extra = self.root / "source-extra"
        for path in (key, hosts, settings, extra):
            path.write_text("further fixture\n" if path == extra else "SETTING=fixture\n")
            path.chmod(0o600)
        destination = self.root / "copies"
        config = {**restore.backup.EXAMPLE, "ssh_key": str(key), "host_keys": str(hosts),
                  "destination": str(destination), "recipient": self.recipient, "database": "relay",
                  "pg_host": "/var/run/postgresql", "pg_user": "relay",
                  "pg_prefix": ["podman", "exec", "-i", self.source.pg],
                  "files": {"settings": str(settings), "extra": str(extra)}}
        config_path = self.root / "backup.json"
        config_path.write_text(json.dumps(config))
        config_path.chmod(0o600)
        result = subprocess.run([sys.executable, str(Path(__file__).with_name("backup-server.py")), str(config_path)],
                                env={**os.environ, "PATH": str(bin_dir) + os.pathsep + os.environ.get("PATH", "")},
                                capture_output=True, text=True, timeout=120)
        self.assertEqual(result.returncode, 0, result.stderr)
        copies = [path for path in destination.iterdir() if restore.backup.good_copy(path)]
        self.assertEqual(len(copies), 1)
        restore.backup.write_json(destination / "last-restore.json", {"counter": 0})
        self.source.close()
        return copies[0]

    def apply(self, stack, folder, settings):
        return restore.restore(folder, self.identity, settings,
                               ("podman", "exec", "-i", stack.pg), ("-U", "relay", "-d", "relay"))


class RealRoundTripTest(RealRestoreSupport, unittest.TestCase):
    def test_round_trip_counter_picture_and_rollback(self):
        self.source.psql("""ALTER DATABASE relay SET statement_timeout = '30s';
 REVOKE CONNECT ON DATABASE relay FROM PUBLIC;
 INSERT INTO users(id,handle,email,password_hash,email_verified_at)
 VALUES(gen_random_uuid(),'fixture', 'fixture@invalid.example','x',now());
 INSERT INTO taste_pictures VALUES(decode(repeat('01',32),'hex'),'image/jpeg',decode('abcd','hex'));
 INSERT INTO devices(id,user_id,platform,push_provider,push_token)
 SELECT gen_random_uuid(),id,'android','fcm','fixture' FROM users;
 INSERT INTO sessions(id,device_id,family_id,refresh_token_hash,expires_at)
 SELECT gen_random_uuid(),id,gen_random_uuid(),decode('01','hex'),now()+interval '1 day' FROM devices;
 INSERT INTO email_codes(id,user_id,purpose,code_hash,expires_at)
 SELECT gen_random_uuid(),id,'reset_password','fixture',now()+interval '1 day' FROM users;
 INSERT INTO conversations(id,kind,direct_key) VALUES(gen_random_uuid(),'direct','fixture');
 INSERT INTO messages(id,conversation_id,sequence_number,sender_id,sender_device_id,client_message_id,content_type,body)
 SELECT gen_random_uuid(),c.id,1,u.id,d.id,gen_random_uuid(),'text',decode('abcd','hex')
 FROM users u CROSS JOIN devices d CROSS JOIN conversations c;
 INSERT INTO push_attempts(id,user_id,device_id,push_generation,kind,conversation_id,event_seq,message_seq,expires_at)
 SELECT gen_random_uuid(),u.id,d.id,0,'message',c.id,1,1,now()+interval '1 day'
 FROM users u CROSS JOIN devices d CROSS JOIN conversations c;
 INSERT INTO outbox_events(topic,user_id,payload) SELECT 'wake',id,'{}' FROM users;""")
        self.assertEqual(self.source.psql("SELECT count(*) FROM pg_db_role_setting WHERE setdatabase = (SELECT oid FROM pg_database WHERE datname='relay')"), "1")
        self.assertEqual(self.source.psql("SELECT count(*) FROM pg_database d, LATERAL aclexplode(coalesce(d.datacl, acldefault('d', d.datdba))) a WHERE d.datname='relay' AND a.grantee=0 AND a.privilege_type='CONNECT'"), "0")
        folder = self.real_copy()
        target = self.stack()
        settings = self.root / "restored-settings"
        self.apply(target, folder, settings)
        self.assertEqual(settings.read_bytes(), b"SETTING=fixture\n")
        extra = self.root / "restored-settings.extra"
        self.assertEqual(extra.read_bytes(), b"further fixture\n")
        self.assertEqual(extra.stat().st_mode & 0o777, 0o600)
        self.assertEqual(target.psql("SELECT count(*) FROM pg_db_role_setting WHERE setdatabase = (SELECT oid FROM pg_database WHERE datname='relay')"), "0")
        self.assertEqual(target.psql("SELECT count(*) FROM pg_database d, LATERAL aclexplode(coalesce(d.datacl, acldefault('d', d.datdba))) a WHERE d.datname='relay' AND a.grantee=0 AND a.privilege_type='CONNECT'"), "1")
        self.assertEqual(target.psql("SELECT encode(bytes,'hex') FROM taste_pictures"), "abcd")
        self.assertEqual(target.psql("SELECT count(*) FROM outbox_events WHERE published_at IS NULL"), "0")
        self.assertEqual(target.psql("SELECT count(*) FROM sessions WHERE revoked_at IS NULL"), "0")
        self.assertEqual(target.psql("SELECT count(*) FROM devices WHERE push_token IS NOT NULL"), "0")
        self.assertEqual(target.psql("SELECT count(*) FROM email_codes WHERE used_at IS NULL"), "0")
        self.assertEqual(target.psql("SELECT count(*) FROM push_attempts WHERE state IN ('waiting','sending')"), "0")
        self.assertEqual(target.psql("SELECT encode(body,'hex') FROM messages"), "abcd")
        first = int(target.psql("SELECT last_event_seq FROM user_event_counters"))
        self.assertEqual(target.psql("SELECT count(*) FROM users WHERE password_hash LIKE '$argon2id$v=19$m=19456,t=2,p=1$%'"), "1")
        self.assertEqual(target.psql("SELECT count(*) FROM user_event_counters WHERE last_event_seq=pruned_before_seq"), "1")
        target.close()
        again = self.stack()
        self.apply(again, folder, self.root / "settings-again")
        second = int(again.psql("SELECT last_event_seq FROM user_event_counters"))
        self.assertGreaterEqual(second, first + 1_000_000_000)
        # Fail after credentials were changed inside the transaction.
        psql = ["podman", "exec", "-i", again.pg, "psql", "-U", "relay", "-d", "relay",
                "-X", "-qAt", "-v", "ON_ERROR_STOP=1"]
        again.psql("""CREATE FUNCTION fail_restore() RETURNS trigger LANGUAGE plpgsql AS $$
 BEGIN RAISE EXCEPTION 'fixture failure'; END $$;
 CREATE TRIGGER fail_restore BEFORE UPDATE ON user_event_counters
 FOR EACH ROW EXECUTE FUNCTION fail_restore();""")
        before = again.psql("SELECT password_hash FROM users")
        record_path = folder.parent / "last-restore.json"
        record = record_path.read_text()
        with self.assertRaises(restore.Failure):
            restore.reset(psql, record_path, second + 1_000_000_000)
        self.assertEqual(again.psql("SELECT password_hash FROM users"), before)
        self.assertEqual(record_path.read_text(), record)


class RealFailedRestoreTest(RealRestoreSupport, unittest.TestCase):
    def test_failed_globals_or_database_remove_settings(self):
        folder = self.copy()
        manifest_path = folder / "manifest.json"
        original = {name: (folder / name).read_bytes() for name in ("globals.age", "database.age")}
        target = self.stack()
        for name in ("globals.age", "database.age"):
            with self.subTest(item=name):
                (folder / name).unlink()
                self.encrypted(folder / name, b"invalid input\n")
                manifest = json.loads(manifest_path.read_text())
                manifest["items"][name] = restore.backup.digest(folder / name)
                restore.backup.write_json(manifest_path, manifest)
                settings = self.root / (name + ".settings")
                with self.assertRaises(restore.Failure):
                    self.apply(target, folder, settings)
                self.assertFalse(settings.exists())
                (folder / name).write_bytes(original[name])
                manifest["items"][name] = restore.backup.digest(folder / name)
                restore.backup.write_json(manifest_path, manifest)


class RealInvalidSettingsTest(RealRestoreSupport, unittest.TestCase):
    def test_invalid_settings_ciphertext_is_removed(self):
        folder = self.copy()
        item = folder / "settings.age"
        item.write_bytes(restore.backup.HEADER + b"invalid ciphertext")
        manifest_path = folder / "manifest.json"
        manifest = json.loads(manifest_path.read_text())
        manifest["items"][item.name] = restore.backup.digest(item)
        restore.backup.write_json(manifest_path, manifest)
        target = self.stack()
        settings = self.root / "bad-settings"
        with self.assertRaises(restore.Failure):
            self.apply(target, folder, settings)
        self.assertFalse(settings.exists())


class RealOldCredentialsTest(RealRestoreSupport, unittest.TestCase):
    def test_old_session_password_and_code_are_refused_by_server(self):
        server = self.source.start_server(BINARY)

        def post(path, payload):
            request = urllib.request.Request(server.url + path, data=json.dumps(payload).encode(),
                                             headers={"Content-Type": "application/json"})
            try:
                with urllib.request.urlopen(request, timeout=10) as response:
                    body = response.read()
                    return response.status, json.loads(body) if body else None
            except urllib.error.HTTPError as error:
                with error:
                    return error.code, None

        address = "fixture@invalid.example"
        password = "a valid old password"
        login = {"handle": "fixture", "password": password, "device": {"platform": "android"}}
        self.assertEqual(post("/v1/auth/register", {"handle": "fixture", "email": address,
                                                    "password": password})[0], 202)
        verify = self.source.next_code(address, restore.isolated_stack.VERIFY_SUBJECT, set())
        self.assertEqual(post("/v1/auth/verify-email", {"email": address, "code": verify,
                                                        "new_password": password})[0], 204)
        status, session = post("/v1/auth/login", login)
        self.assertEqual(status, 200)
        self.assertEqual(post("/v1/auth/password-reset/request", {"email": address})[0], 202)
        old_code = self.source.next_code(address, restore.isolated_stack.RESET_SUBJECT, set())
        server.stop()
        folder = self.copy()
        target = self.stack()
        self.apply(target, folder, self.root / "settings")
        server = target.start_server(BINARY)
        self.assertEqual(post("/v1/auth/login", login)[0], 401)
        self.assertEqual(post("/v1/auth/refresh", {"refresh_token": session["refresh_token"]})[0], 401)
        self.assertEqual(post("/v1/auth/password-reset/confirm", {"email": address, "code": old_code,
                                                                  "new_password": password})[0], 400)


# The phone's side of this reload, with messages that still wait to be sent, is
# a_phone_signed_out_by_a_restored_server_reloads_and_sends_its_queue in crates/relay-core/tests/support/snapshot.rs.
class RealServerReloadTest(RealRestoreSupport, unittest.TestCase):
    def test_server_treats_random_hash_as_wrong_password_and_email_reset_works(self):
        self.source.psql("""INSERT INTO users(id,handle,email,password_hash,email_verified_at)
 VALUES(gen_random_uuid(),'fixture', 'fixture@invalid.example','x',now());
 INSERT INTO users(id,handle,email,password_hash,email_verified_at)
 VALUES(gen_random_uuid(),'fixturepeer', 'peer@invalid.example','x',now());
 INSERT INTO user_event_counters(user_id,last_event_seq) SELECT id,10000 FROM users WHERE handle='fixture';
 INSERT INTO conversations(id,kind,direct_key) VALUES(gen_random_uuid(),'direct','fixture');
 INSERT INTO conversation_counters(conversation_id) SELECT id FROM conversations;
 INSERT INTO conversation_members(conversation_id,user_id) SELECT c.id,u.id FROM conversations c CROSS JOIN users u;""")
        folder = self.copy()
        target = self.stack()
        self.apply(target, folder, self.root / "settings")
        server = target.start_server(BINARY)

        def post(path, payload):
            request = urllib.request.Request(server.url + path, data=json.dumps(payload).encode(),
                                             headers={"Content-Type": "application/json"})
            try:
                with urllib.request.urlopen(request, timeout=10) as response:
                    body = response.read()
                    return response.status, json.loads(body) if body else None
            except urllib.error.HTTPError as error:
                with error:
                    return error.code, None

        login = {"handle": "fixture", "password": "a valid wrong password", "device": {"platform": "android"}}
        self.assertEqual(post("/v1/auth/login", login)[0], 401)
        address = "fixture@invalid.example"
        self.assertEqual(post("/v1/auth/password-reset/request", {"email": address})[0], 202)
        code = target.next_code(address, restore.isolated_stack.RESET_SUBJECT, set())
        self.assertEqual(post("/v1/auth/password-reset/confirm", {
            "email": address, "code": code, "new_password": "a new valid password"})[0], 204)
        login["password"] = "a new valid password"
        status, session = post("/v1/auth/login", login)
        self.assertEqual(status, 200)

        def sync(cursor):
            url = urllib.parse.urlsplit(server.url)
            with socket.create_connection((url.hostname, url.port), timeout=10) as sock, sock.makefile("rb") as stream:
                sock.sendall(("GET /v1/ws HTTP/1.1\r\n"
                              f"Host: {url.netloc}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                              "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: "
                              "dGhlIHNhbXBsZSBub25jZQ==\r\n"
                              f"Authorization: Bearer {session['access_token']}\r\n\r\n").encode())
                self.assertIn(b" 101 ", stream.readline())
                while stream.readline() != b"\r\n":
                    pass
                body = json.dumps({"version": 1, "type": "sync.hello", "request_id": str(uuid.uuid4()),
                                   "payload": {"cursor": cursor, "whole_author_parked": True}}).encode()
                mask = os.urandom(4)
                size = bytes([0x80 | len(body)]) if len(body) < 126 else b"\xfe" + struct.pack("!H", len(body))
                sock.sendall(b"\x81" + size + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(body)))
                header = stream.read(2)
                length = header[1] & 127
                if length == 126:
                    length = struct.unpack("!H", stream.read(2))[0]
                return json.loads(stream.read(length))

        def reload_chat(cursor):
            self.assertEqual(sync(cursor)["type"], "sync.reset_required")
            request = urllib.request.Request(server.url + "/v1/conversations",
                                             headers={"Authorization": "Bearer " + session["access_token"]})
            with urllib.request.urlopen(request, timeout=10) as response:
                self.assertEqual(len(json.load(response)["conversations"]), 1)

        for cursor in (0, 10000, 20000):
            reload_chat(cursor)
        target.psql("""WITH advanced AS (UPDATE user_event_counters SET last_event_seq=last_event_seq+1
 WHERE user_id=(SELECT id FROM users WHERE handle='fixture') RETURNING user_id,last_event_seq)
 INSERT INTO user_events(user_id,event_seq,event_type)
 SELECT user_id,last_event_seq,'message.created' FROM advanced""")
        reload_chat(20000)
        first_head = int(target.psql("SELECT last_event_seq FROM user_event_counters WHERE user_id=(SELECT id FROM users WHERE handle='fixture')"))
        target.close()
        target = self.stack()
        self.apply(target, folder, self.root / "second-settings")
        server = target.start_server(BINARY)
        self.assertEqual(post("/v1/auth/password-reset/request", {"email": address})[0], 202)
        code = target.next_code(address, restore.isolated_stack.RESET_SUBJECT, set())
        self.assertEqual(post("/v1/auth/password-reset/confirm", {
            "email": address, "code": code, "new_password": "a new valid password"})[0], 204)
        status, session = post("/v1/auth/login", login)
        self.assertEqual(status, 200)
        reload_chat(first_head)


if __name__ == "__main__":
    unittest.main()
