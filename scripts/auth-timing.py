#!/usr/bin/env python3
"""Failure-timing distributions per account state (ADR-050, ADR-051, SEC-003).

Starts a throwaway PostgreSQL, Mailpit and a release build of relay-server, then
times registration, login, resend, reset request, wrong-code verify and
wrong-code reset for absent, pending, verified and deleted accounts. Requests
run one at a time, each account is used once per operation (so every request is
admitted), and the order of the four states is shuffled so drift hits them all.

Usage, from anywhere in the repository:

    python3 scripts/auth-timing.py [--samples N] [--seed S] [--runs N]
        [--baseline REV] [--out DIR]

--baseline REV also builds the server of an older revision (git archive into a
temporary folder that is removed afterwards) and alternates old and current
runs with the same seed, load, accounts and statistics, then compares the gaps.
Where the old API differs (verify took no `new_password`), the old server gets
the request the old client sends. --out DIR writes each report to a file.

Optional environment: RELAY_SERVER_BIN (current server binary, instead of
building one), BUILD_WAIT (command run before each build and before measuring),
BUILD_HOLD (the build queue's ticket directory: kept fresh while measuring so
that no queued build starts, and removed afterwards).

The output is a report, not a pass/fail test: equal wall-clock times are not
asserted. A state is marked DIFFERS from `absent` when the median gap is at
least 1 ms, its bootstrap 95% interval excludes zero and both halves of the run
agree on the sign. It exits non-zero only when a request gives an unexpected
status. No password, code or token is printed.
"""

import argparse
import contextlib
import http.client
import io
import json
import os
import platform
import random
import re
import secrets
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from isolated_stack import (  # noqa: E402
    RESET_SUBJECT,
    VERIFY_SUBJECT,
    Failure,
    Stack,
    cargo_build,
    export_revision,
    interrupted,
    main_guard,
    random_password,
)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STATES = ("absent", "pending", "verified", "deleted")
CLEAR_MS = 1.0
# Idle gap between requests (not timed), so background mail from one request
# does not overlap the next measurement.
GAP_SECONDS = 0.01
# SEC-019 admits five registrations per IP and process.
REGISTRATIONS_PER_PROCESS = 5


class Client:
    def __init__(self, url):
        self.address = url.split("//", 1)[1]
        self.connection = http.client.HTTPConnection(self.address, timeout=60)

    def request(self, path, body=None):
        """Returns (status, milliseconds)."""
        payload = None if body is None else json.dumps(body).encode()
        headers = {} if body is None else {"Content-Type": "application/json"}
        started = time.perf_counter()
        self.connection.request("GET" if body is None else "POST", path, payload, headers)
        reply = self.connection.getresponse()
        reply.read()
        return reply.status, (time.perf_counter() - started) * 1000

    def close(self):
        self.connection.close()


def percentile(values, q):
    ordered = sorted(values)
    position = (len(ordered) - 1) * q
    low = int(position)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (position - low)


def interval(statistic, groups, rng, rounds=1000):
    """Bootstrap 95% interval of `statistic` over independently resampled groups."""
    results = [
        statistic(*[rng.choices(group, k=len(group)) for group in groups])
        for _ in range(rounds)
    ]
    return percentile(results, 0.025), percentile(results, 0.975)


def email(state, index):
    return f"t-{state}-{index}@example.com"


def handle(state, index):
    return f"t_{state}_{index}"


def seed_accounts(stack, client, samples):
    """One real registration supplies a genuine password hash; the rest are rows."""
    status, _ = client.request(
        "/v1/auth/register",
        {"handle": "t_template", "email": "t-template@example.com", "password": random_password()},
    )
    if status != 202:
        raise Failure(f"template registration answered {status}")
    for state in ("pending", "verified", "deleted"):
        verified = "now()" if state != "pending" else "NULL"
        deleted = "now()" if state == "deleted" else "NULL"
        stack.psql(
            "INSERT INTO users (id, handle, email, email_verified_at, password_hash, deleted_at) "
            f"SELECT gen_random_uuid(), 't_{state}_' || i, 't-{state}-' || i || '@example.com', "
            f"{verified}, t.password_hash, {deleted} "
            f"FROM generate_series(0, {samples - 1}) AS i, "
            "(SELECT password_hash FROM users WHERE handle = 't_template') AS t;"
        )
    stack.psql("ANALYZE;")


def schedule(samples, rng):
    """Every (state, index) once, the four states shuffled within each round."""
    for index in range(samples):
        states = list(STATES)
        rng.shuffle(states)
        for state in states:
            yield state, index


OPERATIONS = (
    # name, path, expected status, request body
    ("login", "/v1/auth/login", 401, lambda s, i, pw, _: {
        "handle": handle(s, i), "password": pw, "device": {"platform": "ios"}}),
    ("resend", "/v1/auth/verify-email/resend", 202, lambda s, i, pw, _: {"email": email(s, i)}),
    # After resend, so a pending account has a live code to get wrong.
    ("verify", "/v1/auth/verify-email", 400, lambda s, i, pw, code: {
        "email": email(s, i), "code": code, "new_password": pw}),
    ("reset-request", "/v1/auth/password-reset/request", 202,
     lambda s, i, pw, _: {"email": email(s, i)}),
    ("reset-confirm", "/v1/auth/password-reset/confirm", 400, lambda s, i, pw, code: {
        "email": email(s, i), "code": code, "new_password": pw}),
)

# The accounts that hold a live code when a wrong one is sent.
CODE_HOLDERS = {
    "verify": (VERIFY_SUBJECT, ("pending",)),
    "reset-confirm": (RESET_SUBJECT, ("pending", "verified")),
}


def wrong_codes(stack, name, samples):
    """A code per account that cannot be right: offset from the captured one where
    the account holds a code. All are prepared before timing starts, so no state
    gets extra work between its requests."""
    if name not in CODE_HOLDERS:
        return {}
    subject, holders = CODE_HOLDERS[name]
    codes = {}
    for state in STATES:
        for index in range(samples):
            if state in holders:
                real = int(stack.next_code(email(state, index), subject, set()))
                wrong = (real + 1 + secrets.randbelow(10**6 - 1)) % 10**6
            else:
                wrong = secrets.randbelow(10**6)
            codes[state, index] = f"{wrong:06d}"
    return codes


def measure(stack, binary, samples, rng, takes_password):
    server = stack.start_server(binary)
    client = Client(server.url)
    seed_accounts(stack, client, samples)
    password = random_password()
    results = {}
    round_trips = {"/healthz": [], "/readyz": []}
    for _ in range(200):
        for path, values in round_trips.items():
            values.append(client.request(path)[1])

    for name, path, expected, body in OPERATIONS:
        times = {state: [] for state in STATES}
        codes = wrong_codes(stack, name, samples)
        for state, index in schedule(samples, rng):
            request = body(state, index, password, codes.get((state, index)))
            if name == "verify" and not takes_password:
                del request["new_password"]
            status, elapsed = client.request(path, request)
            if status != expected:
                raise Failure(f"{name} for {state}: expected {expected}, got {status}")
            times[state].append(elapsed)
            time.sleep(GAP_SECONDS)
        results[name] = times
        print(f"measured {name}", file=sys.stderr, flush=True)
    client.close()
    server.stop()

    # Registration by the state of the email address; the handle is always free.
    times = {state: [] for state in STATES}
    pending = list(schedule(samples, rng))
    for start in range(0, len(pending), REGISTRATIONS_PER_PROCESS):
        server = stack.start_server(binary)
        client = Client(server.url)
        # Untimed warm-up: opens a database connection and runs one Argon2 job.
        client.request("/v1/auth/password-reset/request", {"email": "warm-up@example.com"})
        for state, index in pending[start:start + REGISTRATIONS_PER_PROCESS]:
            status, elapsed = client.request(
                "/v1/auth/register",
                {"handle": f"n_{state}_{index}", "email": email(state, index), "password": password},
            )
            if status != 202:
                raise Failure(f"register for {state}: expected 202, got {status}")
            times[state].append(elapsed)
            time.sleep(GAP_SECONDS)
        client.close()
        server.stop()
    results["register"] = times
    print("measured register", file=sys.stderr, flush=True)
    return results, round_trips


def report(results, round_trips, rng):
    print(
        "Round trips (ms, p50): /healthz "
        f"{statistics.median(round_trips['/healthz']):.2f}, /readyz (one query) "
        f"{statistics.median(round_trips['/readyz']):.2f}"
    )
    print()
    print("| operation | state | n | p50 | p95 | p99 | IQR | max | p95 95% CI | p95 halves | p50 - absent (95% CI) | |")
    print("|---|---|---|---|---|---|---|---|---|---|---|---|")
    differing = []
    for name, times in results.items():
        base = times["absent"]
        for state in STATES:
            values = times[state]
            half = len(values) // 2
            low, high = interval(lambda v: percentile(v, 0.95), [values], rng)
            gap_text, mark = "-", ""
            if state != "absent":
                gap = statistics.median(values) - statistics.median(base)
                gap_low, gap_high = interval(
                    lambda a, b: statistics.median(a) - statistics.median(b), [values, base], rng
                )
                halves = [
                    statistics.median(values[part]) - statistics.median(base[part])
                    for part in (slice(0, half), slice(half, None))
                ]
                gap_text = f"{gap:+.2f} ({gap_low:+.2f}..{gap_high:+.2f})"
                excludes_zero = gap_low > 0 or gap_high < 0
                same_sign = halves[0] * halves[1] > 0
                if excludes_zero and same_sign:
                    mark = "DIFFERS" if abs(gap) >= CLEAR_MS else "small"
                if mark == "DIFFERS":
                    differing.append(f"{name}/{state} {gap:+.2f} ms")
            print(
                f"| {name} | {state} | {len(values)} | {percentile(values, 0.5):.1f} | "
                f"{percentile(values, 0.95):.1f} | {percentile(values, 0.99):.1f} | "
                f"{percentile(values, 0.75) - percentile(values, 0.25):.1f} | {max(values):.1f} | "
                f"{low:.1f}..{high:.1f} | {percentile(values[:half], 0.95):.1f} / "
                f"{percentile(values[half:], 0.95):.1f} | {gap_text} | {mark} |"
            )
    print()
    print("Stable differences of at least 1 ms from absent:", "; ".join(differing) or "none")


BUILD_PROCESSES = (
    ["-x", "cargo"],
    ["-x", "rustc"],
    ["-f", "engine/.*/flutter_tester"],
    ["-f", "gradlew|GradleWrapperMain|gradle-launcher"],
)


def other_builds():
    """The same processes the shared build queue counts as a running build."""
    return any(
        subprocess.run(["pgrep", *pattern], capture_output=True).returncode == 0
        for pattern in BUILD_PROCESSES
    )


@contextlib.contextmanager
def quiet_machine():
    """Waits for the build queue, holds it, and records any build seen meanwhile."""
    if wait := os.environ.get("BUILD_WAIT"):
        subprocess.run([wait], check=True)
    ticket = os.environ.get("BUILD_HOLD")
    seen, done = threading.Event(), threading.Event()

    def watch():
        while True:
            if ticket:
                os.makedirs(ticket, exist_ok=True)
                os.utime(ticket)
            if other_builds():
                seen.set()
            if done.wait(5):
                return

    watcher = threading.Thread(target=watch, daemon=True)
    watcher.start()
    try:
        yield seen
    finally:
        done.set()
        watcher.join()
        if ticket:
            with contextlib.suppress(OSError):
                os.rmdir(ticket)


def git_revision(revision):
    done = subprocess.run(
        ["git", "-C", ROOT, "rev-parse", "--short", revision], capture_output=True, text=True
    )
    if done.returncode:
        raise Failure("unknown revision")
    return done.stdout.strip()


def environment(revision):
    def sysctl(key):
        done = subprocess.run(["sysctl", "-n", key], capture_output=True, text=True)
        return done.stdout.strip() or "unknown"

    memory = sysctl("hw.memsize")
    memory = f"{int(memory) // 2**30} GiB" if memory.isdigit() else memory
    return (
        f"{sysctl('machdep.cpu.brand_string')}, {os.cpu_count()} cores, {memory}, "
        f"{platform.system()} {platform.release()}; revision {revision}; release server; "
        "PostgreSQL 17 and Mailpit in Podman, reached over forwarded loopback ports"
    )


def takes_password(source):
    """Whether the revision's verify request has `new_password`."""
    with open(os.path.join(source, "crates/relay-protocol/src/http.rs")) as protocol:
        found = re.search(r"struct VerifyEmailRequest \{(.*?)\n\}", protocol.read(), re.S)
    if not found:
        raise Failure("no verify request in that revision")
    return "new_password" in found.group(1)


def one_run(target, seed, samples):
    """One measurement on fresh containers; returns (report text, gaps, build seen)."""
    rng = random.Random(seed)
    output = io.StringIO()
    with Stack("timing") as stack:
        stack.migrate(target["binary"])
        busy_before, load_before = other_builds(), os.getloadavg()[0]
        started = time.monotonic()
        results, round_trips = measure(
            stack, target["binary"], samples, rng, target["takes_password"]
        )
        elapsed = time.monotonic() - started
        busy = busy_before or other_builds()
        with contextlib.redirect_stdout(output):
            print(environment(target["revision"]))
            print(
                f"Samples per cell {samples}, seed {seed}, run {elapsed:.0f} s, "
                f"load average {load_before:.1f} -> {os.getloadavg()[0]:.1f}, "
                f"other build seen: {'YES' if busy else 'no'}"
            )
            if not target["takes_password"]:
                print("Old API: wrong-code verify sends {email, code}, as the old client does.")
            report(results, round_trips, rng)
    gaps = {
        (name, state): statistics.median(times[state]) - statistics.median(times["absent"])
        for name, times in results.items()
        for state in STATES[1:]
    }
    return output.getvalue(), gaps, busy


def comparison(old, new, runs_old, runs_new):
    """Old and new gaps side by side. "Beyond spread" means the smallest new gap
    exceeds the largest old one by more than either revision varied between runs."""
    lines = [
        f"Median gap from the absent account, ms, per run: {old} (old) and {new} (new).",
        "| operation | state | old | new | |new| - |old| (means) | spread old/new | |",
        "|---|---|---|---|---|---|---|",
    ]
    for key in runs_new[0]:
        before = [run[key] for run in runs_old]
        after = [run[key] for run in runs_new]
        spread_old, spread_new = max(before) - min(before), max(after) - min(after)
        growth = statistics.mean(map(abs, after)) - statistics.mean(map(abs, before))
        beyond = min(map(abs, after)) - max(map(abs, before)) > max(spread_old, spread_new)
        mark = ""
        if beyond and min(map(abs, after)) >= CLEAR_MS:
            mark = "CLEARLY LARGER" if growth >= CLEAR_MS else "larger, under 1 ms"
        elif beyond:
            mark = "beyond spread, gap under 1 ms"
        lines.append(
            f"| {key[0]} | {key[1]} | "
            f"{' / '.join(f'{gap:+.2f}' for gap in before)} | "
            f"{' / '.join(f'{gap:+.2f}' for gap in after)} | "
            f"{growth:+.2f} | {spread_old:.2f} / {spread_new:.2f} | {mark} |"
        )
    return "\n".join(lines) + "\n"


def emit(directory, name, text):
    print(text, flush=True)
    if directory:
        with open(os.path.join(directory, name), "w") as out:
            out.write(text)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--samples", type=int, default=100, help="per operation and state")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--runs", type=int, default=1, help="runs per server")
    parser.add_argument("--baseline", help="older revision to measure alongside")
    parser.add_argument("--out", help="directory for the reports")
    options = parser.parse_args()
    if options.out:
        os.makedirs(options.out, exist_ok=True)
    signal.signal(signal.SIGTERM, interrupted)
    work = tempfile.mkdtemp(prefix="relay-cutover-build-")
    try:
        targets = []
        if options.baseline:
            revision = git_revision(options.baseline)
            source = export_revision(ROOT, revision, work)
            old_target = os.path.join(work, "target")
            cargo_build(source, old_target, ["relay-server"], "old", work, release=True)
            targets.append({
                "label": "old",
                "revision": revision,
                "binary": os.path.join(old_target, "release", "relay-server"),
                "takes_password": takes_password(source),
            })
        binary = os.environ.get("RELAY_SERVER_BIN")
        if not binary:
            new_target = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
            cargo_build(ROOT, new_target, ["relay-server"], "new", work, release=True)
            binary = os.path.join(new_target, "release", "relay-server")
        targets.append({
            "label": "new",
            "revision": git_revision("HEAD"),
            "binary": binary,
            "takes_password": True,
        })
        gaps = {target["label"]: [] for target in targets}
        with quiet_machine() as seen:
            for run in range(options.runs):
                for target in targets:
                    text, run_gaps, busy = one_run(target, options.seed + run, options.samples)
                    if busy:
                        seen.set()
                    gaps[target["label"]].append(run_gaps)
                    emit(options.out, f"{target['label']}-run{run + 1}.txt", text)
        if options.baseline:
            text = comparison(
                targets[0]["revision"], targets[1]["revision"], gaps["old"], gaps["new"]
            )
            if seen.is_set():
                text += "A build ran during the measurement: repeat it.\n"
            emit(options.out, "comparison.txt", text)
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main_guard(main)
