#!/usr/bin/env python3
"""Restore an ADR-082 copy into an empty isolated database.

PostgreSQL connection parameters come from the usual PG environment variables;
use a private password file, not a password on the command line.
Every further file in the copy is restored next to the settings file, as
<settings>.<name>. No existing file is overwritten. --drill needs a copy from the
PostgreSQL major version of its own throwaway database.
"""
import argparse
import datetime as dt
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location("backup", Path(__file__).with_name("backup-server.py"))
backup = importlib.util.module_from_spec(spec)
spec.loader.exec_module(backup)
import isolated_stack

Failure = backup.Failure
LIMIT = (2**63 - 1) // 2
BASE = {"database.age", "globals.age", "settings.age"}


def run(command, **kwargs):
    result = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, **kwargs)
    if result.returncode:
        raise Failure("a restore command failed; keep the service closed")
    return result.stdout


def pipe_age(identity, source, command, globals_sql=False):
    age = subprocess.Popen(["age", "-d", "-i", str(identity), str(source)],
                           stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    try:
        target = subprocess.run(command, stdin=age.stdout, stdout=subprocess.DEVNULL,
                                stderr=subprocess.PIPE)
        age.stdout.close()
        age_status = age.wait()
    finally:
        if age.poll() is None:
            age.kill()
            age.wait()
    errors = target.stderr.decode("utf-8", "replace").splitlines()
    # psql's verbose SQLSTATE identifies duplicate roles; every other diagnostic stops.
    role_error = re.compile(r'^(?:psql:<stdin>:\d+: )?ERROR:  42710: role ".*" already exists$')
    location = re.compile(r'^LOCATION:  .*$')
    allowed = globals_sql
    previous_role = False
    for line in errors:
        if role_error.fullmatch(line):
            previous_role = True
        elif location.fullmatch(line) and previous_role:
            previous_role = False
        else:
            allowed = False
    if age_status or target.returncode or (errors and not allowed):
        states = sorted({match.group(1) for line in errors
                         if (match := re.search(r'\bERROR:  ([0-9A-Z]{5}):', line))})
        item = source.name if source.name in {"globals.age", "database.age"} else "item"
        detail = f" (SQLSTATE {', '.join(states)})" if states else ""
        raise Failure(f"decrypting or restoring {item} failed{detail}; keep the service closed")


def scalar(psql, sql):
    return run(psql + ["-c", sql]).decode().strip()


def next_counter(record, started, now):
    if now < started:
        raise Failure("clock is before the copy's recovery point")
    try:
        backup.private(record)
        data = json.loads(record.read_text())
        previous = data["counter"]
        if set(data) != {"counter"} or type(previous) is not int or not 0 <= previous < LIMIT:
            raise ValueError()
    except (OSError, ValueError, TypeError, KeyError, Failure):
        raise Failure("restore counter cannot be read")
    elapsed = now - dt.datetime(1970, 1, 1, tzinfo=dt.timezone.utc)
    micros = (elapsed.days * 86400 + elapsed.seconds) * 1_000_000 + elapsed.microseconds
    value = max(micros, previous + 1_000_000_000)
    if value >= LIMIT:
        raise Failure("restore counter has exhausted its safe range")
    return value


def reset(psql, record, value):
    # Fresh random salt and output form a well-formed PHC hash with no known password.
    sql = f"""BEGIN;
DO $$ BEGIN
 IF EXISTS (SELECT 1 FROM user_event_counters WHERE last_event_seq >= {value})
    OR EXISTS (SELECT 1 FROM user_events WHERE event_seq >= {value}) THEN
   RAISE EXCEPTION 'restore counter is not ahead';
 END IF;
END $$;
UPDATE sessions SET revoked_at = COALESCE(revoked_at, now());
UPDATE devices SET push_provider = NULL, push_token = NULL, push_address_type = NULL,
 push_registered_at = NULL, push_address_digest = NULL;
UPDATE email_codes SET used_at = now() WHERE used_at IS NULL;
UPDATE email_tokens SET used_at = now() WHERE used_at IS NULL;
UPDATE users SET password_hash = '$argon2id$v=19$m=19456,t=2,p=1$' ||
 rtrim(encode(decode(replace(gen_random_uuid()::text, '-', ''), 'hex'), 'base64'), '=') || '$' ||
 rtrim(encode(decode(replace(gen_random_uuid()::text, '-', '') ||
 replace(gen_random_uuid()::text, '-', ''), 'hex'), 'base64'), '=') WHERE deleted_at IS NULL;
INSERT INTO user_event_counters (user_id, last_event_seq, pruned_before_seq)
 SELECT id, {value}, {value} FROM users WHERE deleted_at IS NULL
 ON CONFLICT (user_id) DO UPDATE SET last_event_seq = EXCLUDED.last_event_seq,
 pruned_before_seq = EXCLUDED.pruned_before_seq;
DELETE FROM outbox_events WHERE published_at IS NULL;
DELETE FROM push_attempts WHERE state IN ('waiting', 'sending');
\\echo RESTORE_READY
"""
    process = subprocess.Popen(psql, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, text=True, bufsize=1)
    try:
        process.stdin.write(sql)
        process.stdin.flush()
        if process.stdout.readline().strip() != "RESTORE_READY":
            raise Failure("restore transaction failed")
        backup.write_json(record, {"counter": value})
        process.stdin.write("COMMIT;\n")
        process.stdin.close()
        if process.wait():
            raise Failure("restore transaction did not commit")
    finally:
        if process.poll() is None:
            process.kill()
            process.wait()
        try:
            process.stdin.close()
        except BrokenPipeError:
            pass
        process.stdout.close()


def inspect(copy):
    """Return the start, the further files and the PostgreSQL major version of a good copy."""
    started = backup.good_copy(copy)
    if started is None:
        raise Failure("copy is incomplete or damaged")
    manifest = json.loads((copy / "manifest.json").read_text())
    items = set(manifest["items"])
    # A name becomes part of a path, so it is checked here too.
    if not BASE <= items or any(not re.fullmatch(r"[a-z][a-z0-9_-]{0,63}\.age", name) for name in items):
        raise Failure("copy contains unsupported items")
    inv = manifest["inventory"]
    version = re.match(r"^(\d+)(?:\.|$)", inv["version"])
    if not version or set(inv["extensions"]) != {"plpgsql"} or inv["tablespaces"] != 0:
        raise Failure("unsupported copy inventory")
    return started, [name.removesuffix(".age") for name in sorted(items - BASE)], int(version.group(1))


def check_drill(copy):
    """Refuse a copy that the drill's own PostgreSQL cannot hold, before anything is started."""
    major = inspect(copy)[2]
    own = int(re.search(r"postgres:(\d+)", isolated_stack.PG_IMAGE).group(1))
    if major != own:
        raise Failure(f"the drill needs a copy from PostgreSQL {own} and this one is from {major}; to test it, "
                      f"restore it without --drill into an empty, isolated PostgreSQL {major} database")


def restore(copy, identity, settings, prefix=(), pg_args=()):
    backup.private(identity)
    backup.private(copy.parent, True)
    started, further, version = inspect(copy)
    psql = [*prefix, "psql", *pg_args, "-w", "-X", "-qAt", "-v", "ON_ERROR_STOP=1"]
    major = scalar(psql, "SHOW server_version_num")
    if not major.isdigit() or int(major) // 10000 != version:
        raise Failure("PostgreSQL major version differs from the copy")
    empty = """SELECT NOT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname NOT IN
 ('pg_catalog','information_schema','public') AND nspname NOT LIKE 'pg_toast%')
 AND NOT EXISTS (SELECT 1 FROM pg_depend WHERE refclassid='pg_namespace'::regclass
 AND refobjid='public'::regnamespace) AND NOT EXISTS
 (SELECT 1 FROM pg_extension WHERE extname <> 'plpgsql') AND NOT EXISTS
 (SELECT 1 FROM pg_largeobject_metadata) AND NOT EXISTS
 (SELECT 1 FROM pg_db_role_setting WHERE setdatabase =
 (SELECT oid FROM pg_database WHERE datname=current_database()))"""
    if scalar(psql, empty) != "t":
        raise Failure("target database is not empty")
    database = scalar(psql, "SELECT current_database()")
    if not database or "\n" in database:
        raise Failure("cannot identify target database")
    others = scalar(psql, "SELECT count(*) FROM pg_database WHERE datname NOT IN "
                    "('postgres','template0','template1') AND datname <> current_database()")
    if others != "0":
        raise Failure("target cluster contains other databases")
    for name in ("postgres", "template1"):
        if name != database and scalar(psql + ["-d", name], empty) != "t":
            raise Failure("target cluster contains a nonempty default database")
    record = copy.parent / "last-restore.json"
    next_counter(record, started, dt.datetime.now(dt.timezone.utc))
    outputs = {"settings.age": settings,
               **{name + ".age": settings.with_name(f"{settings.name}.{name}") for name in further}}
    created = []
    success = False
    try:
        for item, path in outputs.items():
            fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            created.append(path)
            with os.fdopen(fd, "wb") as output:
                result = subprocess.run(["age", "-d", "-i", str(identity), str(copy / item)],
                                        stdout=output, stderr=subprocess.DEVNULL)
                output.flush()
                os.fsync(output.fileno())
                if result.returncode:
                    raise Failure("decrypting the settings or a further file failed")
        backup.sync_dir(settings.parent)
        pipe_age(identity, copy / "globals.age", [*prefix, "psql", *pg_args, "-w", "-X", "-q",
                 "-v", "ON_ERROR_STOP=0", "-v", "VERBOSITY=verbose"], True)
        pipe_age(identity, copy / "database.age", [*prefix, "pg_restore", *pg_args, "-w",
                 "-d", database, "--exit-on-error"])
        value = next_counter(record, started, dt.datetime.now(dt.timezone.utc))
        reset(psql, record, value)
        success = True
    finally:
        if not success:
            for path in created:
                path.unlink(missing_ok=True)
    return started


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("copy", type=Path)
    parser.add_argument("identity", type=Path)
    parser.add_argument("settings", type=Path, nargs="?",
                        help="new settings file; further files of the copy become <settings>.<name>")
    parser.add_argument("--drill", action="store_true",
                        help="restore into a throwaway database; the copy must have its PostgreSQL major version")
    parser.add_argument("--init-counter", action="store_true", help="initialize a new backup destination once")
    args = parser.parse_args()
    os.umask(0o077)
    signal.signal(signal.SIGTERM, isolated_stack.interrupted)
    started = time.monotonic()
    if args.drill:
        check_drill(args.copy)
        with tempfile.TemporaryDirectory(prefix="relay-restore-drill-") as directory:
            root = Path(directory)
            copy = root / args.copy.name
            shutil.copytree(args.copy, copy)
            backup.write_json(root / "last-restore.json", {"counter": 0})
            with isolated_stack.Stack("restore") as stack:
                point = restore(copy, args.identity, root / "settings", ("podman", "exec", "-i", stack.pg),
                                ("-U", "relay", "-d", "relay"))
    else:
        if not args.settings:
            raise Failure("settings output path is required")
        backup.private(args.copy.parent, True)
        with (args.copy.parent / ".lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            record = args.copy.parent / "last-restore.json"
            if args.init_counter:
                fd = os.open(record, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
                with os.fdopen(fd, "w") as output:
                    output.write('{"counter": 0}\n')
                    output.flush()
                    os.fsync(output.fileno())
                backup.sync_dir(record.parent)
            point = restore(args.copy, args.identity, args.settings)
    print(f"Recovery point: {point.isoformat()}; elapsed: {time.monotonic() - started:.1f}s")
    print("Database-level settings and privileges, including CONNECT grants, are not restored; "
          "reapply and verify them before opening service.")
    if not args.drill:
        print("Keep service and workers closed. Generate new keys: relay-server keygen <new-private-key-file>")


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt) as error:
        reason = str(error) if isinstance(error, Failure) else type(error).__name__
        print(f"FAIL {reason}; keep the service closed", file=sys.stderr)
        sys.exit(1)
