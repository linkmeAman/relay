"""A throwaway PostgreSQL, Mailpit and relay-server for the cutover rehearsal and
the timing measurement. Everything listens on loopback ports chosen at run time;
the containers have unique names, and `close` removes only those this process
created, by the IDs Podman returned. No image is pulled and no password, code or token is printed.
"""

import json
import os
import re
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.parse
import urllib.request

PG_IMAGE = "docker.io/library/postgres:17-alpine"
MAIL_IMAGE = "docker.io/axllent/mailpit:v1"
VERIFY_SUBJECT = "is your Relay code"
RESET_SUBJECT = "Reset your Relay password"
MIN_FREE_GB = 12


class Failure(Exception):
    """A step did not give the expected result. The message holds no secrets."""


def random_password():
    return "pw-" + secrets.token_urlsafe(18)


def free_port():
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        return probe.getsockname()[1]


def require_free_disk(path):
    free = shutil.disk_usage(path).free / 1e9
    if free < MIN_FREE_GB:
        raise Failure(f"only {free:.0f} GB free; {MIN_FREE_GB} GB required")


def quiet(command, what, **kwargs):
    """Runs a command; on failure reports only `what`, never its arguments."""
    done = subprocess.run(command, capture_output=True, text=True, **kwargs)
    if done.returncode != 0:
        raise Failure(f"{what} failed with exit status {done.returncode}")
    return done.stdout


def interrupted(*_):
    raise KeyboardInterrupt


def export_revision(root, revision, directory):
    """Writes the tracked files of `revision` into `directory`/source."""
    source = os.path.join(directory, "source")
    archive = os.path.join(directory, "source.tar")
    os.makedirs(source)
    quiet(
        ["git", "-C", root, "archive", "--format=tar", "-o", archive, revision],
        "exporting the old revision",
    )
    quiet(["tar", "-xf", archive, "-C", source], "unpacking the old revision")
    os.remove(archive)
    return source


def cargo_build(source, target, packages, label, log_dir, release=False):
    """Builds `packages` offline, after BUILD_WAIT when that is set."""
    require_free_disk(log_dir)
    wait = os.environ.get("BUILD_WAIT")
    if wait:
        subprocess.run([wait], check=True)
    print(f"building {label}", file=sys.stderr, flush=True)
    command = ["cargo", "build", "--locked", "--offline"]
    if release:
        command.append("--release")
    for package in packages:
        command += ["-p", package]
    env = {**os.environ, "CARGO_TARGET_DIR": target, "CARGO_BUILD_JOBS": "2"}
    log_path = os.path.join(log_dir, f"build-{label}.log")
    with open(log_path, "w") as log:
        if subprocess.run(command, cwd=source, env=env, stdout=log, stderr=log).returncode:
            with open(log_path) as failed:
                sys.stderr.write("".join(failed.readlines()[-30:]))
            raise Failure(f"build of {label}")
    require_free_disk(log_dir)


class Server:
    def __init__(self, process, port, log):
        self.process = process
        self.url = f"http://127.0.0.1:{port}"
        self.log = log

    def stop(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=30)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.log.close()


class Stack:
    def __init__(self, label, work_dir=None):
        signal.signal(signal.SIGTERM, interrupted)
        self.owns_dir = work_dir is None
        self.dir = work_dir or tempfile.mkdtemp(prefix="relay-cutover-")
        suffix = f"{label}-{os.getpid()}-{secrets.token_hex(3)}"
        self.pg = f"relay-cutover-pg-{suffix}"
        self.mail = f"relay-cutover-mail-{suffix}"
        self.created = []
        self.servers = []
        self.db_password = secrets.token_hex(16)

    def __enter__(self):
        try:
            self._start_containers()
        except BaseException:
            self.close()
            raise
        return self

    def __exit__(self, *_):
        self.close()

    def _run_container(self, name, arguments, env=None):
        """Creates and starts a container; returns its ID."""
        # Only an ID from a successful create is ever removed: a name that was
        # already taken makes create fail and stays untouched.
        container = quiet(
            ["podman", "create", "--pull=never", "--name", name, *arguments],
            f"creating container {name}",
            env={**os.environ, **(env or {})},
        ).strip()
        self.created.append(container)
        quiet(["podman", "start", container], f"starting container {name}")
        return container

    def _port(self, name, inside):
        mapping = quiet(["podman", "port", name, f"{inside}/tcp"], "reading a port")
        return int(mapping.strip().splitlines()[0].rsplit(":", 1)[1])

    def _start_containers(self):
        # PGDATA outside the image's volume path: no volume is created, and the
        # data (with real fsync) goes away with the container.
        self.pg = self._run_container(
            self.pg,
            [
                "-e", "POSTGRES_USER=relay",
                "-e", "POSTGRES_PASSWORD",
                "-e", "POSTGRES_DB=relay",
                "-e", "PGDATA=/pgdata",
                "--image-volume=ignore",
                "-p", "127.0.0.1::5432",
                PG_IMAGE,
            ],
            env={"POSTGRES_PASSWORD": self.db_password},
        )
        self.mail = self._run_container(
            self.mail,
            [
                "-e", "MP_MAX_MESSAGES=100000",
                "-p", "127.0.0.1::1025",
                "-p", "127.0.0.1::8025",
                MAIL_IMAGE,
            ],
        )
        self.database_url = (
            f"postgres://relay:{self.db_password}@127.0.0.1:{self._port(self.pg, 5432)}/relay"
        )
        self.smtp_url = f"smtp://127.0.0.1:{self._port(self.mail, 1025)}"
        self.mail_api = f"http://127.0.0.1:{self._port(self.mail, 8025)}/api/v1"
        deadline = time.monotonic() + 90
        while True:
            # Over TCP, so the image's temporary socket-only server does not count.
            ready = subprocess.run(
                ["podman", "exec", self.pg, "pg_isready", "-h", "127.0.0.1", "-U", "relay"],
                capture_output=True,
            ).returncode == 0
            if ready:
                try:
                    self._mail_get("/messages?limit=1")
                    return
                except OSError:
                    pass
            if time.monotonic() > deadline:
                raise Failure("PostgreSQL or Mailpit did not become ready")
            time.sleep(0.5)

    def close(self):
        for server in self.servers:
            server.stop()
        for container in self.created:
            subprocess.run(["podman", "rm", "-f", "-v", container], capture_output=True)
        self.created = []
        if self.owns_dir:
            shutil.rmtree(self.dir, ignore_errors=True)

    def psql(self, sql):
        return quiet(
            [
                "podman", "exec", "-i", self.pg,
                "psql", "-U", "relay", "-d", "relay", "-qAt", "-v", "ON_ERROR_STOP=1",
            ],
            "a database statement",
            input=sql,
        ).strip()

    def _server_env(self, port):
        keys = os.path.join(self.dir, "token-keys.json")
        return {
            "PATH": os.environ.get("PATH", ""),
            "RELAY_BIND_ADDR": f"127.0.0.1:{port}",
            "RELAY_DATABASE_URL": self.database_url,
            "RELAY_PUBLIC_BASE_URL": f"http://127.0.0.1:{port}",
            "RELAY_SMTP_URL": self.smtp_url,
            "RELAY_SMTP_FROM": "Relay <no-reply@example.com>",
            "RELAY_TOKEN_KEYS_FILE": keys,
        }

    def migrate(self, binary):
        quiet([binary, "migrate"], "migration", env=self._server_env(0))

    def start_server(self, binary):
        keys = os.path.join(self.dir, "token-keys.json")
        if not os.path.exists(keys):
            quiet([binary, "keygen", keys], "key generation")
        port = free_port()
        log = open(os.path.join(self.dir, "server.log"), "a")
        process = subprocess.Popen(
            [binary], env=self._server_env(port), stdout=log, stderr=log
        )
        server = Server(process, port, log)
        self.servers.append(server)
        deadline = time.monotonic() + 30
        while True:
            if process.poll() is not None:
                raise Failure("relay-server exited during startup")
            try:
                with urllib.request.urlopen(server.url + "/readyz", timeout=2):
                    return server
            except OSError:
                if time.monotonic() > deadline:
                    raise Failure("relay-server did not become ready")
                time.sleep(0.02)

    def _mail_get(self, path):
        with urllib.request.urlopen(self.mail_api + path, timeout=10) as reply:
            return json.load(reply)

    def mail_ids(self, address, subject):
        """IDs of the messages to `address` whose subject ends with `subject`, newest first."""
        query = urllib.parse.quote(f'to:"{address}"')
        found = self._mail_get(f"/search?query={query}&limit=100")
        return [
            m["ID"] for m in found.get("messages") or [] if m["Subject"].endswith(subject)
        ]

    def next_code(self, address, subject, seen):
        """Waits for a message not in `seen` and returns its six-digit code."""
        deadline = time.monotonic() + 30
        while True:
            fresh = [i for i in self.mail_ids(address, subject) if i not in seen]
            if fresh:
                detail = self._mail_get(f"/message/{fresh[0]}")
                if subject == VERIFY_SUBJECT:
                    text = detail["Subject"]
                else:
                    text = detail["Text"].splitlines()[0]
                found = re.search(r"(?<!\d)\d{6}(?!\d)", text)
                if not found:
                    raise Failure("a captured email holds no code")
                seen.add(fresh[0])
                return found.group(0)
            if time.monotonic() > deadline:
                raise Failure("the expected email was not captured")
            time.sleep(0.1)


def main_guard(main):
    """Runs `main`, printing a failure without a traceback (which could show values)."""
    try:
        main()
    except Failure as failure:
        print(f"FAIL {failure}", file=sys.stderr)
        sys.exit(1)
    except KeyboardInterrupt:
        sys.exit(130)
    except Exception as error:
        print(f"FAIL unexpected {type(error).__name__}", file=sys.stderr)
        sys.exit(1)
