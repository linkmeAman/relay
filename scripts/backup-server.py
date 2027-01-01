#!/usr/bin/env python3
"""Fetch an encrypted ADR-082 copy. Run with --example-config for JSON fields.

Use a private config directory and files (mode 0700/0600). PostgreSQL tools
must authenticate non-interactively on the server; do not put passwords here.
Install bash, Python 3, age, sha256sum and PostgreSQL client tools on the server beforehand.
Set server_release to the deployed release and update it when the server changes.
The copy holds the configured database with its own settings and rights, and the roles without
passwords. Rights somebody changed on the default databases postgres and template1 are not in it.
Don't list the token keys: they are never copied, a restore makes new ones (ADR-082).
"""

import argparse
import datetime as dt
import fcntl
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import stat
import subprocess
import sys
import tempfile

HEADER = b"age-encryption.org/v1\n"
LIMIT = dt.timedelta(days=35)
FORMAT = "%Y%m%dT%H%M%SZ"
FINDER = ".DS_Store"  # macOS puts it into every folder somebody looks at
EXAMPLE = {
    "ssh_target": "backup@example.invalid", "ssh_key": "/private/id_backup",
    "host_keys": "/private/known_hosts", "recipient": "age1PUBLICRECIPIENT",
    "destination": "/private/relay-backups", "database": "relay",
    "pg_host": "127.0.0.1", "pg_port": "5432", "pg_user": "backup",
    "pg_prefix": [], "server_release": "release-id",
    "files": {"settings": "/private/relay.env"},
}


REFUSED = ("settings enable matching or deletion, a configured file contains token keys, "
           "or a configured file cannot be read")


class Failure(Exception):
    pass


def private(path, directory=False):
    info = os.lstat(path)
    kind = stat.S_ISDIR(info.st_mode) if directory else stat.S_ISREG(info.st_mode)
    if not kind or info.st_uid != os.getuid() or info.st_mode & 0o077:
        raise Failure("config, key, host key and destination must be private and owned by the current user")


def local_path(value, name):
    if not isinstance(value, str) or not value or "\x00" in value:
        raise Failure(f"{name} must be an absolute local path")
    try:
        path = Path(value).expanduser()
    except RuntimeError:
        raise Failure(f"{name} must be an absolute local path")
    if not path.is_absolute():
        raise Failure(f"{name} must be an absolute local path")
    return path


def load_config(config):
    if not isinstance(config, dict) or set(config) != set(EXAMPLE):
        raise Failure("invalid configuration fields")
    for key in set(EXAMPLE) - {"pg_prefix", "files"}:
        if not isinstance(config[key], str) or not config[key] or "\x00" in config[key]:
            raise Failure("invalid configuration value")
    if config["ssh_target"].startswith("-") or "\n" in config["ssh_target"]:
        raise Failure("invalid SSH target")
    if not isinstance(config["pg_prefix"], list) or any(
        not isinstance(x, str) or not x or "\x00" in x for x in config["pg_prefix"]
    ):
        raise Failure("invalid PostgreSQL command prefix")
    files = config["files"]
    if (not isinstance(files, dict) or "settings" not in files
            or any(not isinstance(k, str) or not re.fullmatch(r"[a-z][a-z0-9_-]{0,63}", k)
                   or k in {"database", "globals"} for k in files)
            or any(not isinstance(x, str) or not x.startswith("/") or "\x00" in x for x in files.values())):
        raise Failure("settings must be an absolute server path")
    for key in ("ssh_key", "host_keys"):
        config[key] = str(local_path(config[key], key))
        private(Path(config[key]))
    return config


def ssh(config, script, output=None):
    known = config["host_keys"].replace("\\", "\\\\").replace('"', '\\"')
    command = ["ssh", "-T", "-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes",
               "-o", "ConnectTimeout=30", "-o", "ServerAliveInterval=30",
               "-o", "ServerAliveCountMax=3", "-o", f'UserKnownHostsFile="{known}"', "-i", config["ssh_key"],
               "--", config["ssh_target"], "bash -c " + shlex.quote(script)]
    try:
        result = subprocess.run(command, stdout=output or subprocess.PIPE, stderr=subprocess.PIPE, timeout=3600)
    except subprocess.TimeoutExpired:
        raise Failure("server command or transfer timed out")
    if result.returncode == 44:
        raise Failure(REFUSED)
    if result.returncode == 42:
        raise Failure("age is missing on the server; no plaintext was sent")
    if result.returncode:
        raise Failure("server command or transfer failed")
    return result.stderr if output else result.stdout


def command(args):
    return shlex.join(args)


def pg(config, tool, database=None):
    args = config["pg_prefix"] + [tool, "-w", "-h", config["pg_host"],
                                  "-p", config["pg_port"], "-U", config["pg_user"]]
    if database is not None:
        name = database.replace("\\", "\\\\").replace("'", "\\'")
        args += ["-d", "dbname='" + name + "'"]
    return args


def inventory(config):
    query = ("SELECT json_build_object('version', current_setting('server_version'), "
             "'databases', (SELECT json_agg(datname ORDER BY datname) FROM pg_database "
             "WHERE datname NOT IN ('template0','template1','postgres') OR datname = current_database()), "
             "'extensions', (SELECT json_object_agg(extname, extversion) FROM pg_extension), "
             "'tablespaces', (SELECT count(*) FROM pg_tablespace "
             "WHERE spcname NOT IN ('pg_default','pg_global')), "
             "'roles', (SELECT json_agg(row_to_json(r) ORDER BY r.rolname) FROM "
             "(SELECT rolname, rolsuper, rolinherit, rolcreaterole, rolcreatedb, rolcanlogin, "
             "rolreplication, rolbypassrls, rolconnlimit, rolvaliduntil FROM pg_roles) r), "
             "'memberships', (SELECT json_agg(m.item ORDER BY m.item::text) FROM "
             "(SELECT to_jsonb(a) - 'oid' || jsonb_build_object('roleid', roleid::regrole::text, "
             "'member', member::regrole::text, 'grantor', grantor::regrole::text) AS item "
             "FROM pg_auth_members a) m), "
             # Values can be private: only their sum is compared, and it is not stored.
             "'role_settings', (SELECT md5(string_agg(s::text, ',' ORDER BY s::text)) FROM pg_db_role_setting s))")
    script = "command -v age >/dev/null 2>&1 || exit 42\n" + command(
        pg(config, "psql", config["database"]) + ["-X", "-qAt", "-v", "ON_ERROR_STOP=1", "-c", query])
    data = json.loads(ssh(config, script))
    if (not isinstance(data, dict) or not isinstance(data.get("version"), str)
            or data.get("databases") != [config["database"]]
            or not isinstance(data.get("extensions"), dict)
            or set(data["extensions"]) != {"plpgsql"} or data.get("tablespaces") != 0
            or not isinstance(data.get("roles"), list)):
        raise Failure("database or extension inventory is outside the supported scope")
    if config["database"] not in ("template0", "template1"):
        empty = ("SELECT NOT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname NOT IN "
                 "('pg_catalog','information_schema','public') AND nspname NOT LIKE 'pg_toast%') "
                 "AND NOT EXISTS (SELECT 1 FROM pg_depend WHERE refclassid='pg_namespace'::regclass "
                 "AND refobjid='public'::regnamespace) AND NOT EXISTS "
                 "(SELECT 1 FROM pg_extension WHERE extname <> 'plpgsql') AND NOT EXISTS "
                 "(SELECT 1 FROM pg_largeobject_metadata) AND NOT EXISTS "
                 "(SELECT 1 FROM pg_db_role_setting WHERE setdatabase = "
                 "(SELECT oid FROM pg_database WHERE datname=current_database()))")
        for database in ("postgres", "template1"):
            if database == config["database"]:
                continue
            check = command(pg(config, "psql", database) + ["-X", "-qAt", "-v", "ON_ERROR_STOP=1", "-c", empty])
            if ssh(config, check).strip() != b"t":
                raise Failure("default database is not empty")
    return data


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as stream:
        if stream.read(len(HEADER)) != HEADER:
            raise Failure("invalid age ciphertext")
        stream.seek(0)
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            sha.update(block)
    size = path.stat().st_size
    if size <= len(HEADER):
        raise Failure("empty age ciphertext")
    return {"size": size, "sha256": sha.hexdigest()}


def write_json(path, value):
    fd, name = tempfile.mkstemp(prefix=".write-", dir=path.parent)
    try:
        with os.fdopen(fd, "w") as stream:
            json.dump(value, stream, sort_keys=True)
            stream.write("\n")
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(name, path)
        sync_dir(path.parent)
    finally:
        if os.path.exists(name):
            os.unlink(name)


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def good_copy(path):
    try:
        started = dt.datetime.strptime(path.name, FORMAT).replace(tzinfo=dt.timezone.utc)
        if (started.strftime(FORMAT) != path.name or path.is_symlink() or not path.is_dir()
                or not stat.S_ISREG((path / "manifest.json").lstat().st_mode)):
            return None
        manifest = json.loads((path / "manifest.json").read_text())
        items = manifest["items"]
        if (manifest["started"] != path.name or not isinstance(items, dict)
                or not {"database.age", "globals.age", "settings.age"} <= set(items)
                or any(not re.fullmatch(r"[a-z][a-z0-9_-]{0,63}\.age", name) for name in items)):
            return None
        if path.is_symlink() or not path.is_dir() or any(
            not stat.S_ISREG((path / name).lstat().st_mode)
            for name in set(items) | {"manifest.json"}
        ):
            return None
        if set(os.listdir(path)) - {FINDER} != set(items) | {"manifest.json"}:
            return None
        if any(digest(path / name) != meta for name, meta in items.items()):
            return None
        return started
    except (OSError, ValueError, KeyError, TypeError, Failure):
        return None


def newest_copy(destination):
    for path in sorted(destination.iterdir(), key=lambda p: p.name, reverse=True):
        if re.fullmatch(r"[0-9]{8}T[0-9]{6}Z", path.name) and (started := good_copy(path)):
            return started
    return None


def current_scheduled_day(latest, now):
    if latest is None or latest > now:
        return False
    local_latest, local_now = latest.astimezone(), now.astimezone()
    return (local_latest.date() - dt.timedelta(days=local_latest.hour < 3)
            == local_now.date() - dt.timedelta(days=local_now.hour < 3))


def remove(path):
    if path.is_symlink() or not path.is_dir():
        path.unlink()
    else:
        shutil.rmtree(path)


def cleanup(destination, now):
    stuck = None
    for path in list(destination.iterdir()):
        try:
            date = dt.datetime.strptime(path.name, FORMAT).replace(tzinfo=dt.timezone.utc)
            due = date.strftime(FORMAT) == path.name and now - date >= LIMIT
        except ValueError:
            due = path.name.startswith(".partial-")
        try:
            if due:
                remove(path)
        except OSError as error:
            stuck = error  # one stuck copy must not keep the others
    sync_dir(destination)
    if stuck:
        raise stuck
    return newest_copy(destination)


# The server returns the sums of exactly the bytes it checked, never their contents.
CHECK_FILES = r'''import hashlib, json, os, re, sys
try:
    paths = sys.argv[1:]  # the settings file is the first
    contents = []
    for path in paths:
        with open(path, "rb") as stream:
            contents.append(stream.read())
    text = contents[0].decode()
    # No guessing what a shell or another reader makes of a line: each line is one plain NAME=value and never goes on in
    # the next, and wherever a switch is named, the whole line must turn it off.
    for line in text.splitlines():
        if line.strip() and not line.lstrip().startswith("#") and (
                line.rstrip().endswith("\\") or not re.match(r"\s*(export\s+)?[A-Za-z_][A-Za-z0-9_]*\s*=", line)):
            raise ValueError()
        for key in ("RELAY_MATCHING", "RELAY_DELETION_ON_OWNER_ONLY_SERVER"):
            if (re.search(key + r"(?![A-Z0-9_])", line) and not line.lstrip().startswith("#")
                    and not re.fullmatch(r"\s*(export\s+)?" + key + r"\s*=\s*(false|'false'|\"false\")\s*(#.*)?", line)):
                raise ValueError()
    tokens = [os.path.realpath(x.strip()) for x in re.findall(r"RELAY_TOKEN_KEYS_FILE\s*=\s*[\"']?([^\"'\n;#]+)", text)]
    for path, data in zip(paths, contents):
        if os.path.realpath(path) in tokens:
            raise ValueError()
        try:
            obj = json.loads(data)
        except (ValueError, UnicodeDecodeError):
            continue
        if isinstance(obj, dict) and "active_kid" in obj and "keys" in obj:
            raise ValueError()
    print(json.dumps([hashlib.sha256(data).hexdigest() for data in contents]))
except Exception:
    print("no")
'''


def check_files(config):
    """Return the sum of each configured file by name, or refuse."""
    names = ["settings", *(name for name in config["files"] if name != "settings")]
    answer = ssh(config, "python3 - " + command([config["files"][name] for name in names])
                 + " <<'RELAY_CHECK'\n" + CHECK_FILES + "RELAY_CHECK\n").strip()
    if answer == b"no":
        raise Failure(REFUSED)
    sums = json.loads(answer)
    if (not isinstance(sums, list) or len(sums) != len(names)
            or any(not isinstance(x, str) or not re.fullmatch(r"[0-9a-f]{64}", x) for x in sums)):
        raise Failure("could not check server files")
    return dict(zip(names, sums))


def stale_warning(latest, now):
    age = now - latest if latest else None
    if age is not None and age >= dt.timedelta(days=7):
        remaining = max(0, math.ceil((LIMIT - age) / dt.timedelta(days=1)))
        return f"; last good copy is {age.days} days old, deleted in {remaining} days"
    return "; no good copy remains" if latest is None else ""


def capture(config, destination, started):
    before = check_files(config)
    inventory_data = inventory(config)
    sources = {
        "database.age": command(pg(config, "pg_dump", config["database"]) + ["--format=custom"]),
        "globals.age": command(pg(config, "pg_dumpall") + ["--globals-only", "--no-role-passwords"]),
        **{name + ".age": command(["cat", "--", path]) for name, path in config["files"].items()},
    }
    partial = Path(tempfile.mkdtemp(prefix=".partial-", dir=destination))
    items = {}
    for name, source in sources.items():
        file_name = name.removesuffix(".age") if name.removesuffix(".age") in config["files"] else None
        setup = finish = ""
        if file_name:
            # Hash the very bytes that age reads. Only pipes are made on the server, never a readable copy.
            setup = ("mkfifo \"$d/source\" || exit 1\n"
                     "(sum=$(sha256sum < \"$d/source\") && printf 'RELAY_SOURCE %s\\n' \"$sum\") >&3 &\nsource_pid=$!\n")
            source += ' | tee "$d/source"'
            finish = 'wait "$source_pid" || exit 1\n'
        script = ("exec 3>&2\nset -o pipefail\ncommand -v age >/dev/null 2>&1 || exit 42\n"
                  "command -v sha256sum >/dev/null 2>&1 || exit 43\n"
                  "umask 077\nd=$(mktemp -d \"${TMPDIR:-/tmp}/relay-backup.XXXXXXXX\") || exit 1\n"
                  "trap 'rm -rf -- \"$d\"' EXIT\n"
                  + setup + "mkfifo \"$d/hash\" || exit 1\n"
                  "(sum=$(sha256sum < \"$d/hash\") && printf 'RELAY_CHECKSUM %s\\n' \"$sum\") >&3 &\nhash_pid=$!\n"
                  + "{ " + source + "; } 2>/dev/null | "
                  + command(["age", "-r", config["recipient"]])
                  + " 2>/dev/null | tee \"$d/hash\"\npipeline=$?\n"
                  "wait \"$hash_pid\"; hash_status=$?\n"
                  "[ \"$pipeline\" -eq 0 ] && [ \"$hash_status\" -eq 0 ] || exit 1\n"
                  + finish + "rm -rf -- \"$d\" || exit 1\ntrap - EXIT")
        path = partial / name
        with path.open("xb") as stream:
            checksum = ssh(config, script, stream)
            stream.flush()
            os.fsync(stream.fileno())
        items[name] = digest(path)
        lines = checksum.splitlines()
        checks = [line.removeprefix(b"RELAY_CHECKSUM ") for line in lines if line.startswith(b"RELAY_CHECKSUM ")]
        if (len(checks) != 1 or not re.fullmatch(rb"[0-9a-f]{64}  -", checks[0])
                or checks[0][:64].decode() != items[name]["sha256"]):
            raise Failure("ciphertext transfer integrity check failed")
        if file_name:
            sums = [line.removeprefix(b"RELAY_SOURCE ") for line in lines if line.startswith(b"RELAY_SOURCE ")]
            if sums != [before[file_name].encode() + b"  -"]:
                raise Failure("server files changed during capture")
    if set(os.listdir(partial)) != set(sources):
        raise Failure("unexpected backup item list")
    if check_files(config) != before:
        raise Failure("server files changed during capture")
    if inventory(config) != inventory_data:
        raise Failure("database inventory changed during capture")
    inventory_data.pop("role_settings", None)
    stamp = started.strftime(FORMAT)
    write_json(partial / "manifest.json", {"started": stamp, "server_release": config["server_release"],
                                            "inventory": inventory_data, "items": items})
    sync_dir(partial)
    target = destination / stamp
    if os.path.lexists(target):
        raise Failure("a copy already exists for this start time")
    os.rename(partial, target)
    sync_dir(destination)
    return stamp


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("config", nargs="?", default="~/.config/relay/backup.json")
    parser.add_argument("--example-config", action="store_true")
    parser.add_argument("--daily", action="store_true", help="skip a successful copy in the current scheduled day")
    args = parser.parse_args()
    if args.example_config:
        print(json.dumps(EXAMPLE, indent=2))
        return 0
    os.umask(0o077)
    def interrupted(*_):
        raise Failure("backup interrupted")
    signal.signal(signal.SIGTERM, interrupted)
    signal.signal(signal.SIGINT, interrupted)
    destination = None
    try:
        try:
            config_path = Path(args.config).expanduser()
            private(config_path.parent, True)
            private(config_path)
            config = json.loads(config_path.read_text())
            value = config["destination"]
        except Exception:
            raise Failure("cannot read a private configuration and destination")
        destination = local_path(value, "destination")
        try:
            destination.mkdir(mode=0o700, parents=True, exist_ok=True)
            private(destination, True)
            marker = destination / ".relay-backup"
            if os.path.lexists(marker):
                if not stat.S_ISREG(marker.lstat().st_mode):
                    raise Failure("destination marker is not a regular file")
            elif any(destination.iterdir()):
                raise Failure("destination is not empty and has no backup marker")
            else:
                marker.touch(mode=0o600, exist_ok=False)
        except OSError:
            raise Failure("cannot access a private destination")
        lock_fd = os.open(destination / ".lock", os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW, 0o600)
        with os.fdopen(lock_fd, "a") as lock:
            try:
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                if args.daily:
                    return 0  # the running copy counts; the next hourly start looks again
                raise Failure("another backup is running")
            started = dt.datetime.now(dt.timezone.utc)
            failure = None
            reason_unknown = False
            try:
                cleanup_failed = False
                try:
                    latest = cleanup(destination, started)
                except Failure:
                    raise
                except Exception:
                    cleanup_failed = True
                    latest = newest_copy(destination)
                config = load_config(config)
                if args.daily and current_scheduled_day(latest, started):
                    if cleanup_failed:
                        cleanup(destination, started)
                    print("Not due")
                    return 0
                stamp = capture(config, destination, started)
            except Exception as error:
                failure = error
            try:
                latest = cleanup(destination, dt.datetime.now(dt.timezone.utc))
            except Exception as error:
                if failure:
                    first = str(failure) if isinstance(failure, Failure) else "backup failed"
                    failure = Failure(first + "; retention cleanup failed")
                else:
                    failure = error
                try:
                    latest = newest_copy(destination)
                except OSError:
                    latest = None
                    reason_unknown = True
            if failure:
                reason = str(failure) if isinstance(failure, Failure) else "backup or cleanup failed"
                reason += ("; newest copy unknown" if reason_unknown
                           else stale_warning(latest, dt.datetime.now(dt.timezone.utc)))
                try:
                    write_json(destination / "last-failure.json", {"started": started.strftime(FORMAT), "reason": reason})
                except OSError:
                    pass
                raise Failure(reason)
            failure_path = destination / "last-failure.json"
            try:
                os.replace(failure_path, destination / "failure-history.json")
            except OSError:
                pass
            sync_dir(destination)
        print(f"OK {stamp}")
        return 0
    except Exception as error:
        reason = str(error) if isinstance(error, Failure) else "backup failed"
        print(f"FAIL {reason}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
