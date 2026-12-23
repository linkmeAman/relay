#!/usr/bin/env python3
"""The throwaway stack removes only containers it created (no Podman is run).

    python3 -m unittest discover -s scripts -p 'test_*.py'
"""

import os
import sys
import tempfile
import unittest
from unittest import mock

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import isolated_stack  # noqa: E402


class ContainerOwnershipTest(unittest.TestCase):
    def start_stack(self, failing):
        """Enters a stack whose Podman fails at `failing` (verb, container kind).

        Returns the containers that cleanup asked Podman to remove.
        """
        removed, kinds = [], {}

        def quiet(command, what, **_):
            verb = command[1]
            if verb == "create":
                kind = command[command.index("--name") + 1].split("-")[2]
                kinds[f"id-{kind}"] = kind
            else:
                kind = kinds[command[2]]
            if (verb, kind) == failing:
                raise isolated_stack.Failure(what)
            return f"id-{kind}\n"

        def run(command, **_):
            self.assertEqual(command[:4], ["podman", "rm", "-f", "-v"])
            removed.append(command[4])

        with tempfile.TemporaryDirectory() as work_dir:
            stack = isolated_stack.Stack("test", work_dir=work_dir)
            with mock.patch.object(isolated_stack, "quiet", quiet):
                with mock.patch.object(isolated_stack.subprocess, "run", run):
                    with self.assertRaises(isolated_stack.Failure):
                        stack.__enter__()
        return removed

    def test_failed_create_removes_nothing(self):
        # For example the name already belongs to someone else's container.
        self.assertEqual(self.start_stack(("create", "pg")), [])

    def test_failed_second_create_removes_only_the_first(self):
        self.assertEqual(self.start_stack(("create", "mail")), ["id-pg"])

    def test_failed_start_removes_our_own_container(self):
        self.assertEqual(self.start_stack(("start", "pg")), ["id-pg"])


if __name__ == "__main__":
    unittest.main()
