#!/usr/bin/env python3
"""Failure-timing distributions per account state (ADR-050, ADR-051, SEC-003).

Starts a throwaway PostgreSQL, Mailpit and a release build of relay-server, then
times registration, login, resend, reset request, wrong-code verify and
wrong-code reset for absent, pending, verified and deleted accounts. Requests
run one at a time, each account is used once per operation (so every request is
admitted), and the order of the four states is shuffled so drift hits them all.

Usage, from anywhere in the repository:

    python3 scripts/auth-timing.py [--samples N] [--seed S]

Optional environment: RELAY_SERVER_BIN (measure this binary instead of building
one), BUILD_WAIT (command run before the build and again before measuring).

The output is a report, not a pass/fail test: equal wall-clock times are not
asserted. A state is marked DIFFERS from `absent` when the median gap is at
least 1 ms, its bootstrap 95% interval excludes zero and both halves of the run
agree on the sign. It exits non-zero only when a request gives an unexpected
status. No password, code or token is printed.
"""

import argparse
import http.client
import json
import os
import platform
import random
import secrets
import statistics
import subprocess
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from isolated_stack import (  # noqa: E402
    Failure,
    Stack,
    main_guard,
    random_password,
    require_free_disk,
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
    ("login", "/v1/auth/login", 401, lambda s, i, pw: {
        "handle": handle(s, i), "password": pw, "device": {"platform": "ios"}}),
    ("resend", "/v1/auth/verify-email/resend", 202, lambda s, i, pw: {"email": email(s, i)}),
    # After resend, so a pending account has a live code to get wrong.
    ("verify", "/v1/auth/verify-email", 400, lambda s, i, pw: {
        "email": email(s, i), "code": f"{secrets.randbelow(10**6):06d}", "new_password": pw}),
    ("reset-request", "/v1/auth/password-reset/request", 202,
     lambda s, i, pw: {"email": email(s, i)}),
    ("reset-confirm", "/v1/auth/password-reset/confirm", 400, lambda s, i, pw: {
        "email": email(s, i), "code": f"{secrets.randbelow(10**6):06d}", "new_password": pw}),
)


def measure(stack, binary, samples, rng):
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
        for state, index in schedule(samples, rng):
            status, elapsed = client.request(path, body(state, index, password))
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


def other_builds():
    return any(
        subprocess.run(["pgrep", "-x", name], capture_output=True).returncode == 0
        for name in ("cargo", "rustc")
    )


def environment():
    def sysctl(key):
        done = subprocess.run(["sysctl", "-n", key], capture_output=True, text=True)
        return done.stdout.strip() or "unknown"

    memory = sysctl("hw.memsize")
    memory = f"{int(memory) // 2**30} GiB" if memory.isdigit() else memory
    revision = subprocess.run(
        ["git", "-C", ROOT, "rev-parse", "--short", "HEAD"], capture_output=True, text=True
    ).stdout.strip()
    return (
        f"{sysctl('machdep.cpu.brand_string')}, {os.cpu_count()} cores, {memory}, "
        f"{platform.system()} {platform.release()}; revision {revision}; release server; "
        "PostgreSQL 17 and Mailpit in Podman, reached over forwarded loopback ports"
    )


def build():
    require_free_disk(ROOT)
    if wait := os.environ.get("BUILD_WAIT"):
        subprocess.run([wait], check=True)
    command = ["cargo", "build", "--release", "--locked", "--offline", "-p", "relay-server"]
    env = {**os.environ, "CARGO_BUILD_JOBS": "2"}
    if subprocess.run(command, cwd=ROOT, env=env, stdout=sys.stderr).returncode:
        raise Failure("release build")
    require_free_disk(ROOT)
    target = os.environ.get("CARGO_TARGET_DIR", os.path.join(ROOT, "target"))
    return os.path.join(target, "release", "relay-server")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--samples", type=int, default=100, help="per operation and state")
    parser.add_argument("--seed", type=int, default=1)
    options = parser.parse_args()
    rng = random.Random(options.seed)
    binary = os.environ.get("RELAY_SERVER_BIN") or build()
    with Stack("timing") as stack:
        stack.migrate(binary)
        if wait := os.environ.get("BUILD_WAIT"):
            subprocess.run([wait], check=True)
        busy_before, load_before = other_builds(), os.getloadavg()[0]
        started = time.monotonic()
        results, round_trips = measure(stack, binary, options.samples, rng)
        elapsed = time.monotonic() - started
        print(environment())
        print(
            f"Samples per cell {options.samples}, seed {options.seed}, run {elapsed:.0f} s, "
            f"load average {load_before:.1f} -> {os.getloadavg()[0]:.1f}, "
            f"other build seen: {'YES' if busy_before or other_builds() else 'no'}"
        )
        report(results, round_trips, rng)


if __name__ == "__main__":
    main_guard(main)
