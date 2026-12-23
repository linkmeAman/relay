#!/usr/bin/env python3
"""Isolated rehearsal of the ADR-050/ADR-051 cutover (REL-017, TST-014).

Builds the last server from before the change out of `git archive`, then proves
on a throwaway database and mail capture:

  a. old server + new CLI: verify succeeds but the chosen password is ignored;
  b. migration keeps a pending account and its code; the new server requires a
     chosen password and refuses the old CLI;
  c. handle conflict and retry, reset of a pending account, used-code replay.

Usage, from anywhere in the repository:

    python3 scripts/cutover-rehearsal.py

Optional environment:
  OLD_REF      commit of the old server (default: the last main commit without
               the change)
  OLD_CLI      an existing `relay` binary from before the change; built from
               OLD_REF when unset
  BUILD_WAIT   command run before each cargo build (a shared build queue)

Only example.com accounts are used. Output shows steps and error codes, never a
password, code or token. Any unexpected result exits non-zero.
"""

import os
import re
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from isolated_stack import (  # noqa: E402
    RESET_SUBJECT,
    VERIFY_SUBJECT,
    Failure,
    Stack,
    main_guard,
    random_password,
    require_free_disk,
)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OLD_REF = os.environ.get("OLD_REF", "d779d41")
NEW_MIGRATION = 6
LOGIN_DELAY = 2.1  # ADR-047: after two failed logins the next one must wait 2 s.


def check(condition, step):
    if not condition:
        raise Failure(step)
    print(f"PASS {step}", flush=True)


def build(source, target, packages, label, log_dir):
    require_free_disk(ROOT)
    wait = os.environ.get("BUILD_WAIT")
    if wait:
        subprocess.run([wait], check=True)
    print(f"building {label}", flush=True)
    command = ["cargo", "build", "--locked", "--offline"]
    for package in packages:
        command += ["-p", package]
    env = {**os.environ, "CARGO_TARGET_DIR": target, "CARGO_BUILD_JOBS": "2"}
    log_path = os.path.join(log_dir, f"build-{label}.log")
    with open(log_path, "w") as log:
        if subprocess.run(command, cwd=source, env=env, stdout=log, stderr=log).returncode:
            with open(log_path) as failed:
                sys.stderr.write("".join(failed.readlines()[-30:]))
            raise Failure(f"build of {label}")
    require_free_disk(ROOT)


class Cli:
    """One CLI profile (its own config directory and saved server)."""

    def __init__(self, stack, binary, name):
        self.binary = binary
        self.env = {
            "PATH": os.environ.get("PATH", ""),
            "RELAY_CONFIG_DIR": os.path.join(stack.dir, f"cli-{name}"),
        }
        os.makedirs(self.env["RELAY_CONFIG_DIR"], mode=0o700, exist_ok=True)

    def run(self, *arguments, password=None):
        """Returns "ok" or the error code the CLI printed."""
        done = subprocess.run(
            [self.binary, *arguments],
            env=self.env,
            input="" if password is None else password + "\n",
            capture_output=True,
            text=True,
            timeout=60,
        )
        if done.returncode == 0:
            return "ok"
        found = re.search(r"(?:^|: )([a-z_]+): ", done.stderr.strip().splitlines()[-1])
        return found.group(1) if found else "unrecognized_error"

    def expect(self, step, outcome, *arguments, password=None):
        got = self.run(*arguments, password=password)
        check(got == outcome, f"{step}: {outcome}" if got == outcome else
              f"{step}: expected {outcome}, got {got}")

    def help(self):
        return subprocess.run(
            [self.binary, "help"], env=self.env, capture_output=True, text=True, timeout=60
        ).stdout


def account_rows(stack, email):
    """The account and its codes, as stored: nothing here is printed."""
    return stack.psql(
        "SELECT u.id, u.handle, u.password_hash, u.email_verified_at, "
        "c.purpose, c.code_hash, c.attempts, c.expires_at, c.used_at "
        "FROM users u JOIN email_codes c ON c.user_id = u.id "
        f"WHERE u.email = '{email}' ORDER BY c.created_at;"
    )


def code_field(stack, email, column):
    return stack.psql(
        f"SELECT c.{column} FROM email_codes c JOIN users u ON u.id = c.user_id "
        f"WHERE u.email = '{email}' AND c.purpose = 'verify_email' "
        "ORDER BY c.created_at DESC LIMIT 1;"
    )


def verified(stack, email):
    return stack.psql(
        f"SELECT email_verified_at IS NOT NULL FROM users WHERE email = '{email}';"
    ) == "t"


def newest_migration(stack):
    return int(stack.psql("SELECT max(version) FROM _sqlx_migrations WHERE success;"))


def register(stack, cli, step, handle, email, password):
    seen = set()
    cli.expect(f"{step} register", "ok", "register", handle, email, password=password)
    return stack.next_code(email, VERIFY_SUBJECT, seen), seen


def wrong(code):
    return "000001" if code == "000000" else "000000"


def rehearse(stack, old_server, old_cli_path, new_server, new_cli_path):
    stack.migrate(old_server)
    check(newest_migration(stack) == NEW_MIGRATION - 1, "setup: empty database on the old schema")
    server = stack.start_server(old_server)
    check(True, "setup: old server started")

    new = Cli(stack, new_cli_path, "new")
    old = Cli(stack, old_cli_path, "old")
    check("--handle" in new.help() and "--handle" not in old.help(), "setup: old and new CLI")
    new.expect("setup new CLI server", "ok", "server", server.url)
    old.expect("setup old CLI server", "ok", "server", server.url)

    # a. The unsafe acceptance that makes the cutover order mandatory.
    provisional, chosen = random_password(), random_password()
    code, _ = register(stack, new, "a.1 old server:", "rehearsal_a", "a@example.com", provisional)
    new.expect(
        "a.2 old server: new CLI verify with a chosen password (204)",
        "ok", "verify", "--email", "a@example.com", code, password=chosen,
    )
    new.expect(
        "a.3 old server: login with the CHOSEN password",
        "invalid_credentials", "login", "rehearsal_a", password=chosen,
    )
    time.sleep(LOGIN_DELAY)
    new.expect(
        "a.4 old server: login with the PROVISIONAL password (unsafe)",
        "ok", "login", "rehearsal_a", password=provisional,
    )
    new.expect("a.5 logout", "ok", "logout")

    # b. A pending account and an active code cross the migration.
    provisional, chosen = random_password(), random_password()
    email = "b@example.com"
    code, _ = register(stack, old, "b.1 old server, old CLI:", "rehearsal_b", email, provisional)
    old.expect("b.2 old server: one wrong code", "invalid_code", "verify", "--email", email, wrong(code))
    before = account_rows(stack, email)
    check(code_field(stack, email, "attempts") == "1", "b.3 one attempt recorded")
    server.stop()
    check(True, "b.4 old server stopped")
    stack.migrate(new_server)
    check(newest_migration(stack) == NEW_MIGRATION, "b.5 new migration applied")
    check(
        account_rows(stack, email) == before,
        "b.6 account, password hash, code, expiry and attempts unchanged",
    )
    server = stack.start_server(new_server)
    check(True, "b.7 new server started")
    new.expect("b.8 point new CLI", "ok", "server", server.url)
    old.expect("b.9 point old CLI", "ok", "server", server.url)
    old.expect(
        "b.10 new server: old CLI verify without a password",
        "invalid_request", "verify", "--email", email, code,
    )
    new.expect(
        "b.11 new server: empty chosen password",
        "invalid_request", "verify", "--email", email, code, password="",
    )
    check(account_rows(stack, email) == before, "b.12 refusals cost no attempt and change nothing")
    new.expect(
        "b.13 new server: provisional password before verify",
        "invalid_credentials", "login", "rehearsal_b", password=provisional,
    )
    new.expect(
        "b.14 new server: verify with a chosen password (204)",
        "ok", "verify", "--email", email, code, password=chosen,
    )
    time.sleep(LOGIN_DELAY)
    new.expect(
        "b.15 new server: provisional password after verify",
        "invalid_credentials", "login", "rehearsal_b", password=provisional,
    )
    time.sleep(LOGIN_DELAY)
    new.expect("b.16 new server: chosen password", "ok", "login", "rehearsal_b", password=chosen)
    new.expect("b.17 logout", "ok", "logout")

    # c. Handle conflict, reset of a pending account, used code.
    first, second = random_password(), random_password()
    code_one, _ = register(stack, new, "c.1 first:", "rehearsal_c", "c1@example.com", random_password())
    code_two, _ = register(stack, new, "c.2 second, same handle:", "rehearsal_c", "c2@example.com", random_password())
    new.expect("c.3 first verify", "ok", "verify", "--email", "c1@example.com", code_one, password=first)
    pending = account_rows(stack, "c2@example.com")
    new.expect(
        "c.4 second verify, handle now claimed",
        "handle_taken", "verify", "--email", "c2@example.com", code_two, password=second,
    )
    check(account_rows(stack, "c2@example.com") == pending, "c.5 the loser is unchanged")
    new.expect(
        "c.6 retry with --handle",
        "ok", "verify", "--email", "c2@example.com", code_two,
        "--handle", "rehearsal_c2", password=second,
    )
    new.expect("c.7 login with the new handle", "ok", "login", "rehearsal_c2", password=second)
    new.expect("c.8 logout", "ok", "logout")

    email, reset_to, chosen = "c3@example.com", random_password(), random_password()
    code, _ = register(stack, new, "c.9 pending:", "rehearsal_c3", email, random_password())
    seen = set()
    new.expect("c.10 forgot-password on the pending account", "ok", "forgot-password", email)
    reset_code = stack.next_code(email, RESET_SUBJECT, seen)
    new.expect(
        "c.11 reset-password on the pending account",
        "ok", "reset-password", "--email", email, reset_code, password=reset_to,
    )
    check(not verified(stack, email), "c.12 still pending after the reset")
    new.expect(
        "c.13 login with the reset password while pending",
        "invalid_credentials", "login", "rehearsal_c3", password=reset_to,
    )
    new.expect("c.14 verify with a chosen password", "ok", "verify", "--email", email, code, password=chosen)
    time.sleep(LOGIN_DELAY)
    new.expect("c.15 login with the chosen password", "ok", "login", "rehearsal_c3", password=chosen)
    new.expect(
        "c.16 second verify with the used code",
        "invalid_code", "verify", "--email", email, code, password=random_password(),
    )
    print("ALL PASS")


def main():
    with Stack("rehearsal") as stack:
        old_source = os.path.join(stack.dir, "old-source")
        os.makedirs(old_source)
        archive = os.path.join(stack.dir, "old.tar")
        for command in (
            ["git", "-C", ROOT, "archive", "--format=tar", "-o", archive, OLD_REF],
            ["tar", "-xf", archive, "-C", old_source],
        ):
            if subprocess.run(command).returncode:
                raise Failure("exporting the old revision")
        old_target = os.path.join(stack.dir, "old-target")
        old_cli = os.environ.get("OLD_CLI")
        packages = ["relay-server"] if old_cli else ["relay-server", "relay-cli"]
        build(old_source, old_target, packages, "old", stack.dir)
        new_target = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
        build(ROOT, new_target, ["relay-server", "relay-cli"], "new", stack.dir)
        rehearse(
            stack,
            os.path.join(old_target, "debug", "relay-server"),
            old_cli or os.path.join(old_target, "debug", "relay"),
            os.path.join(new_target, "debug", "relay-server"),
            os.path.join(new_target, "debug", "relay"),
        )


if __name__ == "__main__":
    main_guard(main)
