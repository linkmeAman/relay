#!/usr/bin/env python3
"""Failure-timing distributions per account state (ADR-050, ADR-051, SEC-003).

Starts a throwaway PostgreSQL, Mailpit and a release build of relay-server, then
times registration, login, resend, reset request, wrong-code verify and
wrong-code reset for absent, pending, verified and deleted accounts. Report requests
run one at a time; gate rounds send four requests concurrently on separate
connections; gate mode covers four requests at the same time only. Each account
is used once per operation (so every request is
admitted), all preparation and fixture checks run outside the timed requests,
the order of the four states is shuffled within each round, and each timed
request is followed outside timing by waiting for any expected email in Mailpit
then a fixed idle period and a cheap `/readyz` readiness check. The fixed idle
period also applies when no email is expected; readiness does not prove that
all background work has finished.

Usage, from anywhere in the repository:

    python3 scripts/auth-timing.py [--samples N] [--bootstrap N] [--seed S]
        [--runs N] [--baseline REV] [--gate] [--out DIR] [--self-check]
    python3 scripts/auth-timing.py --analyse FILE... [--gate]

--baseline REV also builds the server of an older revision (git archive into a
temporary folder that is removed afterwards) and alternates old and current
runs with the same seed, load, accounts and statistics, then compares the gaps.
Where the old API differs (verify took no `new_password`), the old server gets
the request the old client sends. --out DIR writes each report and its raw
timings as JSON; --analyse reproduces reports from those files without a server.
For --analyse --gate, provide exactly the baseline file followed by the current file.
--self-check runs synthetic-data checks on the bootstrap statistics and exits.

Optional environment: RELAY_SERVER_BIN (current server binary, instead of
building one), BUILD_WAIT (command run before each build and before measuring),
BUILD_HOLD (the build queue's ticket directory: kept fresh while measuring so
that no queued build starts, and removed afterwards).

Without --gate the output is a report. Gate mode requires a positive-control baseline.
For every pair of account states that must answer alike, it reports the median
and p95 latency difference with approximate simultaneous 95% bootstrap confidence
intervals obtained by resampling complete rounds across all routes (fixed and printed
seed). This analysis assumes rounds are independent; covers one run, not several. Each
bootstrap error is divided by its comparison's bootstrap standard error; the
95th percentile of the maximum absolute standardized error gives each interval's
multiplier, with a floor at its own single-comparison interval. This studentised
method replaced a common absolute width after the first real run's positive
control failed, not because of the measured server. It classifies each pair
against limits (median -1 to +1 ms, p95 -2 to +2 ms) as `within limits`,
`outside limits`, or `inconclusive` (any interval crossing a limit). It exits
according to the gate classifications when --gate is set; otherwise it exits
non-zero only on a request or fixture failure. No password, code or token is printed.
"""

import argparse
import contextlib
import concurrent.futures
import http.client
import io
import json
import math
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
    random_password,
)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STATES = ("absent", "pending", "verified", "deleted")
STATE_PAIRS = tuple(
    (state_a, state_b)
    for idx, state_b in enumerate(STATES)
    for state_a in STATES[idx + 1 :]
)
MEDIAN_LIMIT_MS = 1.0
P95_LIMIT_MS = 2.0
DEFAULT_SAMPLES = 100
GATE_SAMPLES = 200
GATE_BOOTSTRAP = 1000
LATE_MS = 250.0
IDLE_SECONDS = 0.1
# shortcut: fewer than 20 rounds cannot resolve p95 reliably, upgrade with a validated small-sample method.
MIN_ROUNDS = 20
DEFAULT_BOOTSTRAP = 2000
MAIL_WAIT_TIMEOUT_SECONDS = 30.0
MAIL_POLL_INTERVAL_SECONDS = 0.005
EXPECTED_MAIL = {
    "resend": (VERIFY_SUBJECT, frozenset({"pending"})),
    "reset-request": (RESET_SUBJECT, frozenset({"pending", "verified"})),
    "register": (VERIFY_SUBJECT, frozenset({"absent"})),
}
# SEC-019 admits five registrations per IP and process; running one complete
# round of all four states per server process fits inside the limit and keeps
# process batches aligned with rounds.
REGISTRATIONS_PER_PROCESS = len(STATES)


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
    if not values:
        raise ValueError("percentile requires at least one value")
    ordered = sorted(values)
    position = (len(ordered) - 1) * q
    low = int(position)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (position - low)


def classify_interval(low, high, limit):
    """Classifies one confidence interval [low, high] against [-limit, +limit]."""
    if low >= -limit and high <= limit:
        return "within"
    if low > limit or high < -limit:
        return "outside"
    return "inconclusive"


def classify_pair(med_ci, p95_ci, median_limit=MEDIAN_LIMIT_MS, p95_limit=P95_LIMIT_MS):
    """Combines median and p95 interval checks; crossing a limit is inconclusive."""
    med_status = classify_interval(med_ci[0], med_ci[1], median_limit)
    p95_status = classify_interval(p95_ci[0], p95_ci[1], p95_limit)
    if med_status == "outside" or p95_status == "outside":
        return "outside limits"
    if med_status == "within" and p95_status == "within":
        return "within limits"
    return "inconclusive"


def bootstrap_pairs(times, pairs, rng, rounds=DEFAULT_BOOTSTRAP,
                    median_limit=MEDIAN_LIMIT_MS, p95_limit=P95_LIMIT_MS):
    """Resamples complete rounds across all states and returns pairwise statistics."""
    lengths = {len(values) for values in times.values()}
    if not times or len(lengths) != 1:
        raise ValueError("all states in an operation must have equal round counts")
    n = next(iter(lengths))
    if n == 0:
        raise ValueError("bootstrap requires at least one round")
    if rounds <= 0:
        raise ValueError("bootstrap rounds must be positive")

    states = tuple(times.keys())
    med_boot = {pair: [] for pair in pairs}
    p95_boot = {pair: [] for pair in pairs}
    for _ in range(rounds):
        indices = rng.choices(range(n), k=n)
        meds = {}
        p95s = {}
        for state in states:
            sample = [times[state][i] for i in indices]
            meds[state] = percentile(sample, 0.5)
            p95s[state] = percentile(sample, 0.95)
        for a, b in pairs:
            med_boot[(a, b)].append(meds[a] - meds[b])
            p95_boot[(a, b)].append(p95s[a] - p95s[b])

    summaries = {}
    for a, b in pairs:
        med_diff = percentile(times[a], 0.5) - percentile(times[b], 0.5)
        p95_diff = percentile(times[a], 0.95) - percentile(times[b], 0.95)
        med_ci = (percentile(med_boot[(a, b)], 0.025), percentile(med_boot[(a, b)], 0.975))
        p95_ci = (percentile(p95_boot[(a, b)], 0.025), percentile(p95_boot[(a, b)], 0.975))
        summaries[(a, b)] = {
            "n": n,
            "med_diff": med_diff,
            "med_ci": med_ci,
            "p95_diff": p95_diff,
            "p95_ci": p95_ci,
            "status": classify_pair(med_ci, p95_ci, median_limit, p95_limit),
        }
    return summaries


def simultaneous_pairs(results, pairs, rng, rounds=DEFAULT_BOOTSTRAP):
    """Use the maximum centered bootstrap error across all routes and statistics."""
    lengths = {len(values) for times in results.values() for values in times.values()}
    if not results or len(lengths) != 1 or not next(iter(lengths)) or rounds <= 0:
        raise ValueError("all routes and states need equal nonzero rounds and positive bootstrap rounds")
    n = next(iter(lengths))
    estimates = {}
    for name, times in results.items():
        for a, b in pairs:
            for q in (0.5, 0.95):
                estimates[name, a, b, q] = percentile(times[a], q) - percentile(times[b], q)
    errors_by_stat = {key: [] for key in estimates}
    for _ in range(rounds):
        indices = rng.choices(range(n), k=n)
        for name, times in results.items():
            stats = {state: (percentile(sample, 0.5), percentile(sample, 0.95))
                     for state, values in times.items()
                     for sample in [[values[i] for i in indices]]}
            for a, b in pairs:
                for pos, q in enumerate((0.5, 0.95)):
                    key = (name, a, b, q)
                    error = stats[a][pos] - stats[b][pos] - estimates[key]
                    errors_by_stat[key].append(error)
    standard_errors = {key: statistics.pstdev(errors) for key, errors in errors_by_stat.items()}
    maxima = [max((abs(errors[i]) / standard_errors[key]
                   for key, errors in errors_by_stat.items() if standard_errors[key]), default=0.0)
              for i in range(rounds)]
    multiplier = percentile(maxima, 0.95)
    widths = {key: max(multiplier * standard_errors[key],
                       abs(percentile(errors, 0.025)), abs(percentile(errors, 0.975)))
              for key, errors in errors_by_stat.items()}
    summaries = {}
    for name in results:
        summaries[name] = {}
        for a, b in pairs:
            med = estimates[name, a, b, 0.5]
            p95 = estimates[name, a, b, 0.95]
            med_width, p95_width = widths[name, a, b, 0.5], widths[name, a, b, 0.95]
            med_ci, p95_ci = (med - med_width, med + med_width), (p95 - p95_width, p95 + p95_width)
            status = classify_pair(med_ci, p95_ci) if n >= MIN_ROUNDS else "inconclusive"
            # A degenerate resample cannot establish equivalence for differing data.
            if status == "within limits" and any(
                standard_errors[name, a, b, q] == 0 for q in (0.5, 0.95)
            ) and results[name][a] != results[name][b]:
                status = "inconclusive"
            summaries[name][a, b] = {
                "n": n, "med_diff": med, "med_ci": med_ci,
                "p95_diff": p95, "p95_ci": p95_ci,
                "status": status,
            }
    return summaries


def gate_exit_code(current, baseline):
    """Require every baseline run to detect a difference before evaluating current runs."""
    if not baseline or any(not any(route != "login" and status == "outside limits"
                                   for route, status in run) for run in baseline):
        return 2
    statuses = [(route, status) for run in current for route, status in run]
    if not statuses:
        return 2
    if any(status == "outside limits" for _, status in statuses):
        return 1
    if any(route != "login" and status == "inconclusive" for route, status in statuses):
        return 3
    return 0


def evaluate_pair(values_a, values_b, rng, rounds=DEFAULT_BOOTSTRAP,
                  median_limit=MEDIAN_LIMIT_MS, p95_limit=P95_LIMIT_MS):
    """Computes paired round-bootstrap median/p95 stats for one synthetic pair."""
    if len(values_a) != len(values_b) or not values_a:
        raise ValueError("paired inputs must be non-empty and have equal length")
    return bootstrap_pairs(
        {"a": values_a, "b": values_b},
        [("a", "b")],
        rng,
        rounds=rounds,
        median_limit=median_limit,
        p95_limit=p95_limit,
    )[("a", "b")]


def email(state, index):
    return f"t-{state}-{index}@example.com"


def handle(state, index):
    return f"t_{state}_{index}"


def verify_user_fixtures(stack, samples):
    """Asserts seeded user rows match expected counts before timed requests."""
    counts = stack.psql(
        "SELECT "
        "(SELECT count(*) FROM users WHERE handle = 't_template'), "
        "(SELECT count(*) FROM users WHERE email LIKE 't-absent-%'), "
        "(SELECT count(*) FROM users WHERE email LIKE 't-pending-%' "
        "AND email_verified_at IS NULL AND deleted_at IS NULL), "
        "(SELECT count(*) FROM users WHERE email LIKE 't-verified-%' "
        "AND email_verified_at IS NOT NULL AND deleted_at IS NULL), "
        "(SELECT count(*) FROM users WHERE email LIKE 't-deleted-%' "
        "AND deleted_at IS NOT NULL);"
    )
    expected = f"1|0|{samples}|{samples}|{samples}"
    if counts != expected:
        raise Failure(f"user fixture readiness check failed: expected {expected}, got {counts}")


def verify_code_fixtures(stack, operation, samples):
    """Asserts active email_codes rows match expected counts for `operation`."""
    if operation == "verify":
        purpose = "verify_email"
        expected = f"{samples}|0|0"
    elif operation == "reset-confirm":
        purpose = "reset_password"
        expected = f"{samples}|{samples}|0"
    else:
        return
    stack.psql("ANALYZE email_codes;")
    counts = stack.psql(
        "SELECT "
        "(SELECT count(*) FROM email_codes c JOIN users u ON u.id = c.user_id "
        f"WHERE u.email LIKE 't-pending-%' AND c.purpose = '{purpose}' "
        "AND c.used_at IS NULL AND c.expires_at > now()), "
        "(SELECT count(*) FROM email_codes c JOIN users u ON u.id = c.user_id "
        f"WHERE u.email LIKE 't-verified-%' AND c.purpose = '{purpose}' "
        "AND c.used_at IS NULL AND c.expires_at > now()), "
        "(SELECT count(*) FROM email_codes c JOIN users u ON u.id = c.user_id "
        f"WHERE u.email LIKE 't-deleted-%' AND c.purpose = '{purpose}' "
        "AND c.used_at IS NULL AND c.expires_at > now());"
    )
    if counts != expected:
        raise Failure(
            f"{operation} code fixture readiness check failed: expected {expected}, got {counts}"
        )


def seed_accounts(stack, client, samples):
    """One real registration supplies a genuine password hash; the rest are rows."""
    status, _ = client.request(
        "/v1/auth/register",
        {"handle": "t_template", "email": "t-template@example.com", "password": random_password()},
    )
    if status != 202:
        raise Failure(f"template registration answered {status}")
    # Wait for the template registration's background email task to finish outside timing.
    stack.next_code("t-template@example.com", VERIFY_SUBJECT, set())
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
    verify_user_fixtures(stack, samples)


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
    gets extra work between its requests and prior background mails finish."""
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


def wait_for_mail(stack, address, subject, seen, operation, state,
                  timeout=MAIL_WAIT_TIMEOUT_SECONDS):
    """Waits until an unseen email with `subject` arrives in Mailpit for `address`."""
    deadline = time.monotonic() + timeout
    while True:
        fresh = [i for i in stack.mail_ids(address, subject) if i not in seen]
        if fresh:
            seen.add(fresh[0])
            return fresh[0]
        if time.monotonic() >= deadline:
            raise Failure(
                f"{operation} for {state}: expected email did not arrive within {timeout:.0f}s"
            )
        time.sleep(MAIL_POLL_INTERVAL_SECONDS)


def verify_server_idle(client, operation, state):
    """Checks readiness outside timing; this does not prove background work is idle."""
    status, _ = client.request("/readyz")
    if status != 200:
        raise Failure(f"post-{operation} idle check for {state}: expected 200, got {status}")


def settle_after_request(stack, client, operation, state, index, seen_mail):
    """Waits for expected mail and a fixed idle period, then checks readiness."""
    mail_spec = EXPECTED_MAIL.get(operation)
    if mail_spec is not None:
        subject, mail_states = mail_spec
        if state in mail_states:
            wait_for_mail(stack, email(state, index), subject, seen_mail, operation, state)
    time.sleep(IDLE_SECONDS)
    verify_server_idle(client, operation, state)


def measure_round(stack, url, client, operation, path, expected, index, requests,
                  times, seen_mail, gate):
    if gate:
        clients = [Client(url) for _ in requests]
        try:
            for connection in clients:
                connection.connection.connect()
            barrier = threading.Barrier(len(requests))

            def send(connection, request):
                barrier.wait(timeout=60)
                return connection.request(path, request)

            with concurrent.futures.ThreadPoolExecutor(max_workers=len(requests)) as pool:
                futures = [pool.submit(send, connection, request)
                           for connection, (_, request) in zip(clients, requests)]
                answers = [future.result() for future in futures]
        finally:
            for connection in clients:
                connection.close()
        for (state, _), (status, elapsed) in zip(requests, answers):
            if status != expected:
                raise Failure(f"{operation} for {state}: expected {expected}, got {status}")
            times[state].append(elapsed)
        mail_spec = EXPECTED_MAIL.get(operation)
        if mail_spec:
            subject, mail_states = mail_spec
            for state, _ in requests:
                if state in mail_states:
                    wait_for_mail(stack, email(state, index), subject, seen_mail, operation, state)
        time.sleep(IDLE_SECONDS)
        verify_server_idle(client, operation, "round")
    else:
        for state, request in requests:
            status, elapsed = client.request(path, request)
            if status != expected:
                raise Failure(f"{operation} for {state}: expected {expected}, got {status}")
            times[state].append(elapsed)
            settle_after_request(stack, client, operation, state, index, seen_mail)


def measure(stack, binary, samples, rng, takes_password, gate=False):
    server = stack.start_server(binary)
    client = Client(server.url)
    seed_accounts(stack, client, samples)
    password = random_password()
    results = {}
    seen_mail = set()
    round_trips = {"/healthz": [], "/readyz": []}
    for _ in range(200):
        for path, values in round_trips.items():
            values.append(client.request(path)[1])
    # Untimed Argon2 pool warm-up before timed operations start.
    warmup_status, _ = client.request(
        "/v1/auth/password-reset/request", {"email": "warm-up-ops@example.com"}
    )
    if warmup_status != 202:
        raise Failure(f"warm-up request answered {warmup_status}")
    verify_server_idle(client, "warmup", "absent")

    for name, path, expected, body in OPERATIONS:
        times = {state: [] for state in STATES}
        codes = wrong_codes(stack, name, samples)
        verify_user_fixtures(stack, samples)
        verify_code_fixtures(stack, name, samples)
        time.sleep(IDLE_SECONDS)
        for index in range(samples):
            states = list(STATES)
            rng.shuffle(states)
            requests = []
            for state in states:
                request = body(state, index, password, codes.get((state, index)))
                if name == "verify" and not takes_password:
                    del request["new_password"]
                requests.append((state, request))
            measure_round(stack, server.url, client, name, path, expected, index,
                          requests, times, seen_mail, gate)
        results[name] = times
        print(f"measured {name}", file=sys.stderr, flush=True)
    client.close()
    server.stop()

    # Registration by the state of the email address; the handle is always free.
    verify_user_fixtures(stack, samples)
    times = {state: [] for state in STATES}
    pending = list(schedule(samples, rng))
    for start in range(0, len(pending), REGISTRATIONS_PER_PROCESS):
        server = stack.start_server(binary)
        client = Client(server.url)
        # Untimed warm-up opens database connections and runs Argon2 jobs.
        if gate:
            measure_round(stack, server.url, client, "register-warmup",
                          "/v1/auth/password-reset/request", 202, 0,
                          [(state, {"email": "warm-up@example.com"}) for state in STATES],
                          {state: [] for state in STATES}, seen_mail, True)
        else:
            warmup_status, _ = client.request(
                "/v1/auth/password-reset/request", {"email": "warm-up@example.com"}
            )
            if warmup_status != 202:
                raise Failure(f"register warm-up answered {warmup_status}")
            verify_server_idle(client, "register-warmup", "absent")
        time.sleep(IDLE_SECONDS)
        batch = pending[start:start + REGISTRATIONS_PER_PROCESS]
        index = batch[0][1]
        requests = [(state, {"handle": f"n_{state}_{index}", "email": email(state, index),
                             "password": password}) for state, _ in batch]
        measure_round(stack, server.url, client, "register", "/v1/auth/register", 202,
                      index, requests, times, seen_mail, gate)
        client.close()
        server.stop()
    results["register"] = times
    print("measured register", file=sys.stderr, flush=True)
    return results, round_trips


def report(results, round_trips, rng, bootstrap_rounds, gate=False):
    all_stats = simultaneous_pairs(results, STATE_PAIRS, rng, rounds=bootstrap_rounds)
    late = {name: {state: sum(value - min(round_values) > LATE_MS
                                  for value, round_values in zip(times[state], zip(*times.values())))
                   for state in STATES} for name, times in results.items()}
    print("Requests: " + ("four concurrent connections per round" if gate else "one at a time"))
    print(f"After expected mail, each {'round' if gate else 'request'} has a fixed "
          f"{IDLE_SECONDS:.1f} s idle period and a readiness check.")
    print(
        "Round trips (ms, p50): /healthz "
        f"{statistics.median(round_trips['/healthz']):.2f}, /readyz (one query) "
        f"{statistics.median(round_trips['/readyz']):.2f}"
    )
    print()
    print("| operation | state | n | p50 | p95 | p99 | p99.9 | IQR | max |")
    print("|---|---|---|---|---|---|---|---|---|")
    for name, times in results.items():
        for state in STATES:
            values = times[state]
            print(
                f"| {name} | {state} | {len(values)} | {percentile(values, 0.5):.1f} | "
                f"{percentile(values, 0.95):.1f} | {percentile(values, 0.99):.1f} | "
                f"{percentile(values, 0.999):.1f} | "
                f"{percentile(values, 0.75) - percentile(values, 0.25):.1f} | {max(values):.1f} |"
            )
    print(f"Late answers (>{LATE_MS:g} ms behind the fastest in the same round): " +
          "; ".join(f"{name}/" + ", ".join(f"{state}={late[name][state]}" for state in STATES)
                    for name in results))
    n = len(next(iter(next(iter(results.values())).values())))
    print(f"If the count is zero, {n} rounds bound the late-answer rate at "
          f"{100 * (1 - 0.05 ** (1 / n)):.2f}% (upper 95% bound, assuming independent rounds).")
    print()
    print(
        f"Pairwise equivalence report (limits: median -{MEDIAN_LIMIT_MS:.0f} to +{MEDIAN_LIMIT_MS:.0f} ms, "
        f"p95 -{P95_LIMIT_MS:.0f} to +{P95_LIMIT_MS:.0f} ms; simultaneous 95% bootstrap CI "
        f"across {len(results) * len(STATE_PAIRS) * 2} statistic comparisons, resampling complete rounds; "
        f"{'gate' if gate else 'report only'}):"
    )
    print("| operation | pair | n | median diff (95% CI) | p95 diff (95% CI) | classification |")
    print("|---|---|---|---|---|---|")
    counts = {"within limits": 0, "outside limits": 0, "inconclusive": 0}
    outside = []
    inconclusive = []
    for name, times in results.items():
        pair_stats = all_stats[name]
        for a, b in STATE_PAIRS:
            st = pair_stats[(a, b)]
            med_lo, med_hi = st["med_ci"]
            p95_lo, p95_hi = st["p95_ci"]
            status = st["status"]
            if gate and status == "within limits" and (late[name][a] or late[name][b]):
                status = "inconclusive"
            st["status"] = status
            counts[status] += 1
            if status == "outside limits":
                outside.append(f"{name}/{a}-{b} (med {st['med_diff']:+.2f}, p95 {st['p95_diff']:+.2f})")
            elif status == "inconclusive":
                inconclusive.append(f"{name}/{a}-{b} (med {st['med_diff']:+.2f}, p95 {st['p95_diff']:+.2f})")
            print(
                f"| {name} | {a} - {b} | {st['n']} | "
                f"{st['med_diff']:+.2f} ({med_lo:+.2f}..{med_hi:+.2f}) | "
                f"{st['p95_diff']:+.2f} ({p95_lo:+.2f}..{p95_hi:+.2f}) | {status}"
                f"{' (not part of the pass decision)' if gate and name == 'login' and status == 'inconclusive' else ''} |"
            )
    print()
    print(
        f"Summary: {counts['within limits']} within limits, "
        f"{counts['outside limits']} outside limits, "
        f"{counts['inconclusive']} inconclusive"
    )
    if outside:
        print("Outside limits:", "; ".join(outside))
    if inconclusive:
        print("Inconclusive:", "; ".join(inconclusive))

    return [(name, st["status"]) for name, pairs in all_stats.items() for st in pairs.values()]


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


def one_run(target, seed, samples, bootstrap_rounds, gate=False):
    """One measurement on fresh containers; returns report, gaps, build flag and statuses."""
    rng = random.Random(seed)
    boot_rng = random.Random(seed)
    output = io.StringIO()
    with Stack("timing") as stack:
        stack.migrate(target["binary"])
        busy_before, load_before = other_builds(), os.getloadavg()[0]
        started = time.monotonic()
        results, round_trips = measure(
            stack, target["binary"], samples, rng, target["takes_password"], gate
        )
        elapsed = time.monotonic() - started
        busy = busy_before or other_builds()
        with contextlib.redirect_stdout(output):
            print(environment(target["revision"]))
            print(
                f"Samples per cell {samples}, seed {seed}, bootstrap {bootstrap_rounds} "
                f"(complete rounds), run {elapsed:.0f} s, "
                f"load average {load_before:.1f} -> {os.getloadavg()[0]:.1f}, "
                f"other build seen: {'YES' if busy else 'no'}"
            )
            if not target["takes_password"]:
                print("Old API: wrong-code verify sends {email, code}, as the old client does.")
            statuses = report(results, round_trips, boot_rng, bootstrap_rounds, gate)
    gaps = {
        (name, state): statistics.median(times[state]) - statistics.median(times["absent"])
        for name, times in results.items()
        for state in STATES[1:]
    }
    raw = {"revision": target["revision"], "label": target["label"], "seed": seed,
           "bootstrap": bootstrap_rounds, "gate": gate, "results": results,
           "round_trips": round_trips, "build_seen": busy}
    return output.getvalue(), gaps, busy, statuses, raw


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
        if beyond and min(map(abs, after)) >= MEDIAN_LIMIT_MS:
            mark = "CLEARLY LARGER" if growth >= MEDIAN_LIMIT_MS else "larger, under 1 ms"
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


def save_raw(directory, name, raw):
    with open(os.path.join(directory, name), "w") as out:
        json.dump(raw, out, allow_nan=False)


def analyse(paths, gate):
    if gate and len(paths) != 2:
        raise Failure("--analyse --gate requires one baseline file followed by one current file")
    runs = []
    for path in paths:
        with open(path) as source:
            raw = json.load(source)
        results, trips = raw["results"], raw["round_trips"]
        if (set(results) != {op[0] for op in OPERATIONS} | {"register"}
                or set(trips) != {"/healthz", "/readyz"}
                or not isinstance(raw["seed"], int) or not isinstance(raw["bootstrap"], int)
                or raw["bootstrap"] <= 0 or not isinstance(raw["gate"], bool)
                or any(set(times) != set(STATES) for times in results.values())):
            raise Failure("invalid timing file")
        arrays = [values for times in results.values() for values in times.values()] + list(trips.values())
        if any(not isinstance(values, list) or not values or any(
            isinstance(value, bool) or not isinstance(value, (int, float))
            or not math.isfinite(value) or value < 0 for value in values
        ) for values in arrays):
            raise Failure("invalid timing values")
        if gate and not raw["gate"]:
            raise Failure("gate analysis requires concurrent gate measurements")
        if gate and (raw.get("build_seen") is not False):
            raise Failure("gate analysis requires measurements with no build seen")
        if gate and (raw["bootstrap"] < GATE_BOOTSTRAP
                     or any(len(values) < GATE_SAMPLES for times in results.values()
                            for values in times.values())):
            raise Failure("gate requires at least 200 samples and 1000 bootstrap rounds")
        if gate and raw.get("label") != ("old" if not runs else "new"):
            raise Failure("gate analysis requires baseline then current measurements")
        print(f"Revision {raw['revision']}; seed {raw['seed']}; bootstrap {raw['bootstrap']}")
        runs.append(report(results, trips, random.Random(raw["seed"]), raw["bootstrap"], raw["gate"]))
    if gate:
        return gate_exit_code([runs[1]], [runs[0]])
    return 0


def self_check():
    """Synthetic-data self-checks for the round-bootstrap statistics and classifier."""
    n = 100
    # 1. Within limits (even with large shared round drift, because complete rounds are resampled).
    drift = [20.0 + i * 0.25 for i in range(n)]
    within_a = [d + (0.15 if i % 2 == 0 else 0.25) for i, d in enumerate(drift)]
    within_b = list(drift)
    res = evaluate_pair(within_a, within_b, random.Random(42), rounds=500)
    assert res["status"] == "within limits", f"expected within limits, got {res}"

    # 2. Outside limits on median (+2.5 ms).
    med_out_a = [d + 2.5 for d in drift]
    res = evaluate_pair(med_out_a, within_b, random.Random(42), rounds=500)
    assert res["status"] == "outside limits", f"expected outside limits, got {res}"

    # 3. Outside limits on p95 only (median diff ~0, top 15% tail +5.0 ms).
    tail_a = [d + (5.0 if i >= 85 else 0.0) for i, d in enumerate(drift)]
    res = evaluate_pair(tail_a, within_b, random.Random(42), rounds=500)
    assert res["med_ci"][0] >= -MEDIAN_LIMIT_MS and res["med_ci"][1] <= MEDIAN_LIMIT_MS, res
    assert res["status"] == "outside limits", f"expected outside limits on p95, got {res}"

    # 4. Inconclusive when CI crosses a limit (never within limits).
    cross_a = [d + (0.6 if i % 2 == 0 else 1.4) for i, d in enumerate(drift)]
    res = evaluate_pair(cross_a, within_b, random.Random(42), rounds=500)
    assert res["status"] == "inconclusive", f"expected inconclusive, got {res}"
    assert classify_pair((-0.5, 1.01), (-0.5, 0.5)) == "inconclusive"
    assert classify_pair((-1.01, 0.5), (-0.5, 0.5)) == "inconclusive"
    assert classify_pair((-0.5, 0.5), (-2.01, 0.5)) == "inconclusive"

    # 5. Fixed seed produces identical results.
    r1 = evaluate_pair(cross_a, within_b, random.Random(7), rounds=300)
    r2 = evaluate_pair(cross_a, within_b, random.Random(7), rounds=300)
    assert r1 == r2, "fixed seed must be deterministic"

    # 6. Post-request settling waits for expected mail, skips mail for non-mail
    # states while checking /readyz, and fails clearly on timeout.
    class FakeStack:
        def __init__(self, mail_map):
            self.mail_map = mail_map
            self.calls = []

        def mail_ids(self, address, subject):
            self.calls.append((address, subject))
            return self.mail_map.get((address, subject), [])

    class FakeClient:
        def __init__(self, status=200):
            self.status = status
            self.paths = []

        def request(self, path, body=None):
            self.paths.append((path, body))
            return self.status, 0.1

    seen = set()
    fake_stack = FakeStack({(email("pending", 0), VERIFY_SUBJECT): ["m1"]})
    fake_client = FakeClient()
    settle_after_request(fake_stack, fake_client, "resend", "pending", 0, seen)
    assert seen == {"m1"} and fake_client.paths == [("/readyz", None)]
    settle_after_request(fake_stack, fake_client, "resend", "absent", 0, seen)
    assert len(fake_stack.calls) == 1 and fake_client.paths == [("/readyz", None), ("/readyz", None)]

    try:
        wait_for_mail(FakeStack({}), email("pending", 1), VERIFY_SUBJECT, seen, "resend", "pending", timeout=0.01)
    except Failure as err:
        assert "t-pending-1@example.com" not in str(err)
    else:
        raise AssertionError("missing expected mail must fail")
    print("auth-timing statistics self-check: OK")


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--samples", type=int, help="per operation and state")
    parser.add_argument("--gate", action="store_true", help="classify the run and require a baseline")
    parser.add_argument("--bootstrap", type=int, default=DEFAULT_BOOTSTRAP, help="bootstrap rounds")
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--runs", type=int, default=1, help="runs per server")
    parser.add_argument("--baseline", help="older revision to measure alongside")
    parser.add_argument("--out", help="directory for the reports")
    parser.add_argument("--analyse", nargs="+", metavar="FILE", help="report saved raw measurements")
    parser.add_argument("--self-check", action="store_true", help="run statistical self-checks and exit")
    options = parser.parse_args()
    if options.self_check:
        self_check()
        return
    if options.analyse:
        if options.baseline or options.out:
            parser.error("--analyse cannot be combined with --baseline or --out")
        return analyse(options.analyse, options.gate)
    if options.gate and not options.baseline:
        print("FAIL --gate requires --baseline", file=sys.stderr)
        return 2
    if options.samples is None:
        options.samples = GATE_SAMPLES if options.gate else DEFAULT_SAMPLES
    if options.samples <= 0 or options.bootstrap <= 0 or options.runs <= 0:
        parser.error("samples, bootstrap and runs must be positive")
    if options.gate and (options.samples < GATE_SAMPLES or options.bootstrap < GATE_BOOTSTRAP):
        parser.error("gate requires at least 200 samples and 1000 bootstrap rounds")
    if options.gate:
        if "RELAY_SERVER_BIN" in os.environ:
            raise Failure("gate refuses RELAY_SERVER_BIN")
        dirty = subprocess.run(["git", "-C", ROOT, "status", "--porcelain", "--untracked-files=no"],
                               capture_output=True, text=True)
        if dirty.returncode:
            raise Failure("could not check tracked files")
        if dirty.stdout:
            raise Failure("gate requires clean tracked files")
        head = subprocess.check_output(["git", "-C", ROOT, "rev-parse", "HEAD"], text=True).strip()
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
        if options.gate:
            current_head = subprocess.check_output(["git", "-C", ROOT, "rev-parse", "HEAD"], text=True).strip()
            dirty = subprocess.run(["git", "-C", ROOT, "status", "--porcelain", "--untracked-files=no"],
                                   capture_output=True, text=True)
            if dirty.returncode:
                raise Failure("could not check tracked files")
            if current_head != head or dirty.stdout:
                raise Failure("HEAD or tracked files changed during builds")
        targets.append({
            "label": "new",
            "revision": git_revision("HEAD"),
            "binary": binary,
            "takes_password": True,
        })
        gaps = {target["label"]: [] for target in targets}
        statuses = {target["label"]: [] for target in targets}
        raw_runs = []
        with quiet_machine() as seen:
            for run in range(options.runs):
                for target in targets:
                    text, run_gaps, busy, run_statuses, raw = one_run(
                        target, options.seed + run, options.samples, options.bootstrap, options.gate
                    )
                    if busy:
                        seen.set()
                    gaps[target["label"]].append(run_gaps)
                    statuses[target["label"]].append(run_statuses)
                    emit(options.out, f"{target['label']}-run{run + 1}.txt", text)
                    raw_runs.append((f"{target['label']}-run{run + 1}.json", raw))
                    if options.out:
                        save_raw(options.out, *raw_runs[-1])
        if options.out:
            for name, raw in raw_runs:
                raw["build_seen"] = raw["build_seen"] or seen.is_set()
                save_raw(options.out, name, raw)
        if options.baseline:
            text = comparison(
                targets[0]["revision"], targets[1]["revision"], gaps["old"], gaps["new"]
            )
            if seen.is_set():
                text += "A build ran during the measurement: repeat it.\n"
            emit(options.out, "comparison.txt", text)
        if options.gate:
            if seen.is_set():
                print("FAIL a build was seen during measurement", file=sys.stderr)
                return 2
            code = gate_exit_code(statuses["new"], statuses["old"])
            if code == 2:
                print("FAIL baseline positive control did not show an outside-limits comparison", file=sys.stderr)
            return code
    finally:
        shutil.rmtree(work, ignore_errors=True)


def gate_main():
    try:
        return main() or 0
    except Failure as error:
        print(f"FAIL {error}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        return 130
    except Exception as error:
        print(f"FAIL unexpected {type(error).__name__}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(gate_main())
