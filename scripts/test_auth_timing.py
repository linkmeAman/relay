#!/usr/bin/env python3
"""Synthetic-data self-checks for scripts/auth-timing.py statistics.

    python3 -m unittest discover -s scripts -p 'test_*.py'
"""

import importlib.util
import contextlib
import io
import os
import random
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

SCRIPTS_DIR = os.path.dirname(os.path.abspath(__file__))
SPEC = importlib.util.spec_from_file_location(
    "auth_timing", os.path.join(SCRIPTS_DIR, "auth-timing.py")
)
auth_timing = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(auth_timing)


class AuthTimingStatsTest(unittest.TestCase):
    def test_studentised_widths_follow_each_comparison(self):
        rng = random.Random(91)
        times = {"a": [10 + rng.gauss(0, 0.1) for _ in range(100)],
                 "b": [10 + rng.gauss(0, 0.1) for _ in range(100)],
                 "c": [10 + rng.gauss(0, 30) for _ in range(100)]}
        stats = auth_timing.simultaneous_pairs(
            {"route": times}, [("a", "b"), ("c", "b")], random.Random(2), rounds=300)["route"]
        quiet = stats["a", "b"]["med_ci"]
        noisy = stats["c", "b"]["med_ci"]
        self.assertLess(quiet[1] - quiet[0], 0.5)
        self.assertGreater(noisy[1] - noisy[0], 2)

    def test_realistic_shared_round_noise_detects_shift(self):
        rng = random.Random(11)
        shared = [rng.uniform(-8, 8) for _ in range(200)]
        reference = [20 + value for value in shared]
        unshifted = [value + rng.gauss(0, 0.2) for value in reference]
        for shift, expected in ((0, "within limits"), (4, "outside limits")):
            result = auth_timing.simultaneous_pairs(
                {"route": {"a": [value + shift for value in unshifted], "b": reference}},
                [("a", "b")], random.Random(7), rounds=300)
            self.assertEqual(result["route"]["a", "b"]["status"], expected)
        noisy_a = [value + rng.gauss(0, 2) for value in reference]
        noisy_b = [value + rng.gauss(0, 2) for value in reference]
        for shift in (0, 4):
            result = auth_timing.simultaneous_pairs(
                {"route": {"a": [value + shift for value in noisy_a], "b": noisy_b}},
                [("a", "b")], random.Random(7), rounds=300)
            status = result["route"]["a", "b"]["status"]
            if shift:
                self.assertEqual(status, "outside limits")
            else:
                self.assertNotEqual(status, "outside limits")

    def test_null_familywise_coverage(self):
        # At 5%, 200 experiments have a binomial standard error of 3.1 cases;
        # 16 is approximately two standard errors above the expected 10.
        rng = random.Random(1234)
        simultaneous_misses = single_misses = 0
        pairs = [("a", "b"), ("a", "c"), ("b", "c")]
        for _ in range(200):
            shared = [rng.gauss(20, 4) for _ in range(40)]
            times = {state: [value + rng.gauss(0, 2) for value in shared]
                     for state in ("a", "b", "c")}
            single_rng = random.Random()
            single_rng.setstate(rng.getstate())
            result = auth_timing.simultaneous_pairs({"route": times}, pairs, rng, rounds=60)
            single = {"route": auth_timing.bootstrap_pairs(times, pairs, single_rng, rounds=60)}
            simultaneous_misses += any(row[ci][0] > 0 or row[ci][1] < 0
                                       for row in result["route"].values() for ci in ("med_ci", "p95_ci"))
            single_misses += any(row[ci][0] > 0 or row[ci][1] < 0
                                 for row in single["route"].values() for ci in ("med_ci", "p95_ci"))
        self.assertLessEqual(simultaneous_misses, 16)
        self.assertGreater(single_misses, 16)

    def test_null_familywise_false_outside_rate(self):
        # 200 experiments, 60 bootstrap resamples each; 16/200 is below
        # 5% plus two binomial standard errors (about 8.1%).
        rng = random.Random(1234)
        false_outside = 0
        for _ in range(200):
            shared = [rng.gauss(20, 4) for _ in range(40)]
            times = {state: [value + rng.gauss(0, 2) for value in shared]
                     for state in ("a", "b", "c")}
            result = auth_timing.simultaneous_pairs(
                {"route": times}, [("a", "b"), ("a", "c"), ("b", "c")], rng, rounds=60)
            false_outside += any(row["status"] == "outside limits" for row in result["route"].values())
        self.assertLessEqual(false_outside, 16)

    def test_zero_spread_and_degenerate_bootstrap(self):
        pair = [("a", "b")]
        equal = {"a": [10.0] * 30, "b": [10.0] * 30}
        result = auth_timing.simultaneous_pairs({"route": equal}, pair, random.Random(3), rounds=30)
        self.assertEqual(result["route"]["a", "b"]["status"], "within limits")
        flat = {"a": [10.1] * 30, "b": [10.0] * 30}
        result = auth_timing.simultaneous_pairs({"route": flat}, pair, random.Random(3), rounds=30)
        self.assertEqual(result["route"]["a", "b"]["status"], "inconclusive")
        # One resample has zero estimated error but cannot prove equivalence.
        varying = {"a": [10.0 + i % 2 for i in range(30)], "b": [10.0] * 30}
        result = auth_timing.simultaneous_pairs({"route": varying}, pair, random.Random(3), rounds=1)
        self.assertNotEqual(result["route"]["a", "b"]["status"], "within limits")

    def test_saved_raw_analysis_reproduces_report(self):
        results = {name: {state: [10.0 + i / 100 for i in range(30)] for state in auth_timing.STATES}
                   for name in [op[0] for op in auth_timing.OPERATIONS] + ["register"]}
        raw = {"revision": "abc123", "label": "new", "seed": 8, "bootstrap": 30,
               "gate": False, "results": results,
               "round_trips": {"/healthz": [0.1], "/readyz": [0.2]}}
        direct, replay = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(direct):
            auth_timing.report(results, raw["round_trips"], random.Random(8), 30)
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "raw.json")
            auth_timing.save_raw(directory, "raw.json", raw)
            with contextlib.redirect_stdout(replay):
                self.assertEqual(auth_timing.analyse([path], False), 0)
            raw["label"], raw["gate"], raw["bootstrap"], raw["build_seen"] = "old", True, 1000, False
            raw["results"] = {name: {state: values * 7 for state, values in times.items()}
                              for name, times in results.items()}
            auth_timing.save_raw(directory, "old.json", raw)
            raw["label"] = "new"
            auth_timing.save_raw(directory, "new.json", raw)
            old, new = os.path.join(directory, "old.json"), os.path.join(directory, "new.json")
            with mock.patch.object(auth_timing, "report", side_effect=[
                [("resend", "outside limits")], [("resend", "inconclusive")]
            ]), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(auth_timing.analyse([old, new], True), 3)
            with self.assertRaises(auth_timing.Failure):
                auth_timing.analyse([new], True)
            for field, value in (("build_seen", True), ("bootstrap", 999)):
                invalid = dict(raw, label="old", **{field: value})
                auth_timing.save_raw(directory, "invalid.json", invalid)
                with self.assertRaises(auth_timing.Failure):
                    auth_timing.analyse([os.path.join(directory, "invalid.json"), new], True)
            invalid = dict(raw, label="old", results=results)
            auth_timing.save_raw(directory, "invalid.json", invalid)
            with self.assertRaises(auth_timing.Failure):
                auth_timing.analyse([os.path.join(directory, "invalid.json"), new], True)
        self.assertEqual(replay.getvalue().split("\n", 1)[1], direct.getvalue())

    def test_self_check_synthetic_data(self):
        auth_timing.self_check()

    def test_bootstrap_pairs_complete_rounds_and_all_pairs(self):
        n = 80
        drift = [15.0 + 0.3 * i for i in range(n)]
        times = {
            "absent": [d for d in drift],
            "pending": [d + 0.1 for d in drift],
            "verified": [d + 2.4 for d in drift],
            "deleted": [d + (0.7 if i % 2 == 0 else 1.3) for i, d in enumerate(drift)],
        }
        report = auth_timing.bootstrap_pairs(
            times, auth_timing.STATE_PAIRS, random.Random(123), rounds=400
        )
        self.assertEqual(set(report.keys()), set(auth_timing.STATE_PAIRS))
        self.assertEqual(report[("pending", "absent")]["status"], "within limits")
        self.assertEqual(report[("verified", "absent")]["status"], "outside limits")
        self.assertEqual(report[("deleted", "absent")]["status"], "inconclusive")
        self.assertEqual(report[("verified", "pending")]["status"], "outside limits")

    def test_simultaneous_classifications_and_small_samples(self):
        pairs = [("a", "b")]
        equal = {"a": [10.0] * 80, "b": [10.0] * 80}
        shifted = {"a": [14.0] * 80, "b": [10.0] * 80}
        noisy = {"a": [10.0 + (2.0 if i % 2 else 0.0) for i in range(80)],
                 "b": [10.0] * 80}
        small = {"a": [10.0] * 5, "b": [10.0] * 5}
        for data, expected in ((equal, "within limits"), (shifted, "outside limits"),
                               (noisy, "inconclusive"), (small, "inconclusive")):
            with self.subTest(expected=expected, size=len(data["a"])):
                result = auth_timing.simultaneous_pairs(
                    {"route": data}, pairs, random.Random(7), rounds=300)
                self.assertEqual(result["route"]["a", "b"]["status"], expected)

    def test_simultaneous_intervals_cover_single_intervals(self):
        rng = random.Random(19)
        times = {state: [rng.gauss(10 + i, 3) for _ in range(80)]
                 for i, state in enumerate(auth_timing.STATES)}
        single = auth_timing.bootstrap_pairs(times, auth_timing.STATE_PAIRS,
                                             random.Random(42), rounds=300)
        simultaneous = auth_timing.simultaneous_pairs(
            {"first": times, "second": times}, auth_timing.STATE_PAIRS,
            random.Random(42), rounds=300)["first"]
        for pair in auth_timing.STATE_PAIRS:
            for stat in ("med_ci", "p95_ci"):
                self.assertLessEqual(simultaneous[pair][stat][0], single[pair][stat][0] + 1e-10)
                self.assertGreaterEqual(simultaneous[pair][stat][1], single[pair][stat][1] - 1e-10)

    def test_gate_exit_codes_and_control(self):
        control = [[("resend", "within limits"), ("resend", "outside limits")]]
        for statuses, expected in (([("resend", "within limits")], 0),
                                   ([("resend", "outside limits"), ("resend", "inconclusive")], 1),
                                   ([("resend", "within limits"), ("resend", "inconclusive")], 3),
                                   ([("login", "inconclusive")], 0),
                                   ([("login", "outside limits")], 1)):
            self.assertEqual(auth_timing.gate_exit_code([statuses], control), expected)
        self.assertEqual(auth_timing.gate_exit_code([[("resend", "outside limits")]], [[("login", "outside limits")]]), 2)
        self.assertEqual(auth_timing.gate_exit_code([[("resend", "within limits")]], []), 2)
        self.assertEqual(auth_timing.gate_exit_code([], control), 2)
        with mock.patch.object(auth_timing, "main", side_effect=auth_timing.Failure("fixture failed")):
            self.assertEqual(auth_timing.gate_main(), 2)
        with mock.patch.object(auth_timing, "main", side_effect=OSError("request failed")):
            self.assertEqual(auth_timing.gate_main(), 2)
        with mock.patch("sys.argv", ["auth-timing.py", "--gate"]):
            self.assertEqual(auth_timing.gate_main(), 2)

    def test_late_answers_and_gate_classification(self):
        trips = {"/healthz": [0.1], "/readyz": [0.1]}
        for count, within in ((0, 6), (2, 3), (6, 3)):
            rng = random.Random(1)
            times = {state: [500 + rng.gauss(0, 0.3) for _ in range(200)] for state in auth_timing.STATES}
            times["pending"][:count] = [value + 500 for value in times["pending"][:count]]
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                statuses = auth_timing.report({"resend": times}, trips, random.Random(9), 100, True)
            self.assertIn(f"pending={count}", output.getvalue())
            self.assertIn("1.49%", output.getvalue())
            self.assertEqual(sum(status == "within limits" for _, status in statuses), within)
            if count:
                self.assertIn(("resend", "inconclusive"), statuses)
            else:
                self.assertTrue(all(status == "within limits" for _, status in statuses))

    def test_concurrent_round_status_mail_and_times(self):
        class Connection:
            def connect(self):
                pass

        class FakeClient:
            bad_state = None

            def __init__(self, url):
                self.connection = Connection()

            def request(self, path, body=None):
                return (500 if body == self.bad_state else 202), answer_times[body]

            def close(self):
                pass

        requests = [(state, state) for state in auth_timing.STATES]
        answer_times = {state: float(index + 1) for index, state in enumerate(auth_timing.STATES)}
        times = {state: [] for state in auth_timing.STATES}
        with mock.patch.object(auth_timing, "Client", FakeClient), \
             mock.patch.object(auth_timing, "wait_for_mail") as mail, \
             mock.patch.object(auth_timing, "verify_server_idle"), \
             mock.patch.object(auth_timing.time, "sleep"):
            auth_timing.measure_round(None, "url", None, "reset-request", "/", 202, 0,
                                      requests, times, set(), True)
            self.assertEqual({state: len(values) for state, values in times.items()},
                             {state: 1 for state in auth_timing.STATES})
            self.assertEqual(times, {state: [value] for state, value in answer_times.items()})
            self.assertEqual({call.args[5] for call in mail.call_args_list}, {"pending", "verified"})
            self.assertEqual(mail.call_count, 2)
            FakeClient.bad_state = "deleted"
            with self.assertRaises(auth_timing.Failure):
                auth_timing.measure_round(None, "url", None, "reset-request", "/", 202, 0,
                                          requests, {state: [] for state in auth_timing.STATES}, set(), True)

    def test_cli_gate_guards_and_interrupt(self):
        script = os.path.join(SCRIPTS_DIR, "auth-timing.py")
        result = subprocess.run([sys.executable, script, "--gat"], capture_output=True)
        self.assertEqual(result.returncode, 2)
        self.assertIn(b"unrecognized arguments", result.stderr)
        for args in (["--gate", "--baseline", "HEAD", "--samples", "199"],
                     ["--gate", "--baseline", "HEAD", "--bootstrap", "999"]):
            with mock.patch("sys.argv", [script, *args]), self.assertRaises(SystemExit) as error:
                auth_timing.main()
            self.assertEqual(error.exception.code, 2)
        with mock.patch.object(auth_timing, "main", side_effect=KeyboardInterrupt):
            self.assertEqual(auth_timing.gate_main(), 130)
        with mock.patch("sys.argv", [script, "--gate", "--baseline", "HEAD"]), \
             mock.patch.dict(os.environ, {"RELAY_SERVER_BIN": ""}):
            with self.assertRaises(auth_timing.Failure):
                auth_timing.main()
        with mock.patch("sys.argv", [script, "--gate", "--baseline", "HEAD"]), \
             mock.patch.dict(os.environ, {}, clear=True), \
             mock.patch.object(auth_timing.subprocess, "run", return_value=mock.Mock(returncode=0, stdout=" M file\n")):
            with self.assertRaises(auth_timing.Failure):
                auth_timing.main()

    def test_gate_rejects_changes_during_builds(self):
        clean = mock.Mock(returncode=0, stdout="")
        dirty = mock.Mock(returncode=0, stdout=" M file\n")
        for heads, final_status in ((["first", "second"], clean), (["first", "first"], dirty)):
            with self.subTest(heads=heads, dirty=bool(final_status.stdout)), \
                 mock.patch("sys.argv", ["auth-timing.py", "--gate", "--baseline", "HEAD"]), \
                 mock.patch.dict(os.environ, {}, clear=True), \
                 mock.patch.object(auth_timing.subprocess, "run", side_effect=[clean, final_status]), \
                 mock.patch.object(auth_timing.subprocess, "check_output", side_effect=heads), \
                 mock.patch.object(auth_timing, "git_revision", return_value="old"), \
                 mock.patch.object(auth_timing, "export_revision", return_value="source"), \
                 mock.patch.object(auth_timing, "takes_password", return_value=True), \
                 mock.patch.object(auth_timing, "cargo_build"), \
                 mock.patch.object(auth_timing, "quiet_machine") as quiet:
                with self.assertRaisesRegex(auth_timing.Failure, "HEAD or tracked files changed"):
                    auth_timing.main()
                quiet.assert_not_called()

    def test_boundary_classification_never_treats_crossing_as_within(self):
        self.assertEqual(auth_timing.classify_pair((-1.0, 1.0), (-2.0, 2.0)), "within limits")
        self.assertEqual(auth_timing.classify_pair((-1.01, 1.0), (-0.5, 0.5)), "inconclusive")
        self.assertEqual(auth_timing.classify_pair((-0.5, 1.01), (-0.5, 0.5)), "inconclusive")
        self.assertEqual(auth_timing.classify_pair((-0.5, 0.5), (-2.01, 2.0)), "inconclusive")
        self.assertEqual(auth_timing.classify_pair((-0.5, 0.5), (-0.5, 2.01)), "inconclusive")
        self.assertEqual(auth_timing.classify_pair((1.01, 2.0), (-0.5, 0.5)), "outside limits")
        self.assertEqual(auth_timing.classify_pair((-0.5, 0.5), (-3.0, -2.01)), "outside limits")

    def test_settle_after_request_mail_and_symmetric_idle_check(self):
        class DelayedStack:
            def __init__(self, arrive_on_poll):
                self.arrive_on_poll = arrive_on_poll
                self.polls = []

            def mail_ids(self, address, subject):
                self.polls.append((address, subject))
                if len(self.polls) >= self.arrive_on_poll:
                    return ["msg-1"]
                return []

        class RecordingClient:
            def __init__(self, status=200):
                self.status = status
                self.requests = []

            def request(self, path, body=None):
                self.requests.append((path, body))
                return self.status, 0.2

        # Mail-causing states wait for Mailpit arrival, then verify server idleness.
        for op, state, subj in (
            ("resend", "pending", auth_timing.VERIFY_SUBJECT),
            ("reset-request", "pending", auth_timing.RESET_SUBJECT),
            ("reset-request", "verified", auth_timing.RESET_SUBJECT),
            ("register", "absent", auth_timing.VERIFY_SUBJECT),
        ):
            seen = set()
            stack = DelayedStack(arrive_on_poll=2)
            client = RecordingClient()
            auth_timing.settle_after_request(stack, client, op, state, 3, seen)
            self.assertEqual(len(stack.polls), 2)
            self.assertEqual(stack.polls[0][1], subj)
            self.assertEqual(seen, {"msg-1"})
            self.assertEqual(client.requests, [("/readyz", None)])

        # Non-mail states skip Mailpit and run the same /readyz idle check.
        for op, state in (
            ("login", "absent"),
            ("resend", "absent"),
            ("resend", "verified"),
            ("verify", "pending"),
            ("reset-request", "absent"),
            ("reset-request", "deleted"),
            ("reset-confirm", "verified"),
            ("register", "pending"),
        ):
            seen = set()
            stack = DelayedStack(arrive_on_poll=1)
            client = RecordingClient()
            auth_timing.settle_after_request(stack, client, op, state, 3, seen)
            self.assertEqual(stack.polls, [])
            self.assertEqual(client.requests, [("/readyz", None)])

    def test_wait_for_mail_timeout_and_idle_failure(self):
        class EmptyStack:
            def mail_ids(self, address, subject):
                return []

        class FailingClient:
            def request(self, path, body=None):
                return 503, 0.1

        with self.assertRaises(auth_timing.Failure) as ctx:
            auth_timing.wait_for_mail(
                EmptyStack(),
                auth_timing.email("pending", 0),
                auth_timing.VERIFY_SUBJECT,
                set(),
                "resend",
                "pending",
                timeout=0.01,
            )
        self.assertIn("did not arrive", str(ctx.exception))
        self.assertNotIn("@", str(ctx.exception))

        with self.assertRaises(auth_timing.Failure):
            auth_timing.verify_server_idle(FailingClient(), "login", "absent")


if __name__ == "__main__":
    unittest.main()
