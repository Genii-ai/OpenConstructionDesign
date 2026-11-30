# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
"""Tests of tools/known_tests.py: python tools/test_known_tests.py."""
import contextlib
import glob
import io
import os
import re
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import known_tests as k  # noqa: E402

UNFIN = {"ddc-gen": {"mep::a", "mep::b"}}
TIMING = {"ddc-render": {"t::frame"}}

# one red binary; the captured output of a test holds an indented line and a fake passed line
RED = """\
     Running tests/gen.rs (target/debug/deps/gen-1)

running 4 tests
test ok::one ... ok
test ok::panics - should panic ... ok
test mep::a ... FAILED
test new::broken ... FAILED

failures:

---- mep::a stdout ----
    not a test name
test mep::b ... ok
error: printed by the test

failures:
    mep::a
    new::broken

test result: FAILED. 2 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s

\x1b[1m\x1b[91merror\x1b[0m: test failed, to rerun pass `-p ddc-gen --test gen`
\x1b[1m\x1b[91merror\x1b[0m: 1 target failed:
    `-p ddc-gen --test gen`
"""
LISTED = RED.replace("test new::broken ... FAILED\n", "").replace("    new::broken\n", "").replace(
    "2 passed; 2 failed", "2 passed; 1 failed")
QUIET = """\
running 3 tests
.F.
failures:

---- mep::a stdout ----
boom

failures:
    mep::a

test result: FAILED. 2 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s

error: test failed, to rerun pass `-p ddc-gen --test gen`
error: 1 target failed:
    `-p ddc-gen --test gen`
"""
CRASH = """\
     Running tests/crash.rs (target/debug/deps/crash-1)

running 1 test
error: test failed, to rerun pass `-p ddc-gen --test crash`

Caused by:
  process didn't exit successfully: `crash-1` (exit code: 0xc00000fd, STATUS_STACK_OVERFLOW)
"""
COMPILE = "error[E0425]: cannot find value `x` in this scope\nerror: could not compile `ddc-gen`\n"


def outcome(text, rc):
    o = k.Outcome()
    o.add(text.splitlines(), rc)
    return o


def verdict(crate, o, out=None, summary=""):
    with mock.patch.dict(os.environ, {"GITHUB_STEP_SUMMARY": summary}), \
            contextlib.redirect_stdout(io.StringIO()) as s:
        rc = k.report(crate, o, UNFIN, TIMING, out)
    return rc, s.getvalue()


class Policy(unittest.TestCase):
    def test_unlisted_failure_blocks(self):
        self.assertEqual(k.classify("ddc-gen", {"x::y"}, set(), UNFIN, TIMING), (["x::y"], [], [], []))

    def test_listed_failures_do_not_block(self):
        self.assertEqual(k.classify("ddc-gen", {"mep::a"}, set(), UNFIN, TIMING), ([], ["mep::a"], [], []))
        self.assertEqual(k.classify("ddc-render", {"t::frame"}, set(), UNFIN, TIMING), ([], [], ["t::frame"], []))

    def test_passed_unfinished_entry_is_stale(self):
        self.assertEqual(k.classify("ddc-gen", set(), {"mep::a", "x"}, UNFIN, TIMING), ([], [], [], ["mep::a"]))

    def test_passed_timing_entry_is_fine(self):
        self.assertEqual(k.classify("ddc-render", set(), {"t::frame"}, UNFIN, TIMING), ([], [], [], []))

    def test_a_list_holds_only_for_its_crate(self):
        self.assertEqual(k.classify("ddc-new", {"mep::a", "t::frame"}, set(), UNFIN, TIMING),
                         (["mep::a", "t::frame"], [], [], []))


class Verdict(unittest.TestCase):
    def test_unlisted_failure_is_red(self):
        rc, text = verdict("ddc-gen", outcome(RED, 101))
        self.assertEqual(rc, 1)
        self.assertIn("not blocking: 1\n    mep::a\nFailed tests: 1\n    new::broken\n", text)

    def test_only_listed_failures_are_green(self):
        o = outcome(LISTED, 101)
        self.assertEqual((o.failed, o.passed, o.problems), ({"mep::a"}, {"ok::one", "ok::panics"}, []))
        self.assertEqual(verdict("ddc-gen", o)[0], 0)

    def test_stale_unfinished_entry_is_red(self):
        rc, text = verdict("ddc-gen", outcome("test mep::b ... ok\n", 0))
        self.assertEqual(rc, 1)
        self.assertIn("ddc-gen mep::b now passes, remove it from tests/unfinished.txt", text)

    def test_stale_timing_entry_is_green(self):
        self.assertEqual(verdict("ddc-render", outcome("test t::frame ... ok\n", 0))[0], 0)

    def test_quiet_output_is_read_and_the_missing_stale_check_is_said(self):
        rc, text = verdict("ddc-gen", outcome(QUIET, 101))
        self.assertEqual(rc, 0)
        self.assertIn("2 tests passed without a name (-q)", text)

    def test_crash_next_to_listed_failures_is_red(self):
        self.assertEqual(verdict("ddc-gen", outcome(LISTED + CRASH, 101))[0], 1)

    def test_compile_error_is_red_and_shown(self):
        rc, text = verdict("ddc-gen", outcome(COMPILE, 101))
        self.assertEqual(rc, 1)
        self.assertIn("error[E0425]", text)

    def test_incomplete_list_of_failures_is_red(self):
        self.assertEqual(verdict("ddc-gen", outcome(LISTED.replace("1 failed", "2 failed"), 101))[0], 1)

    def test_files_and_summary(self):
        with tempfile.TemporaryDirectory() as d:
            s = os.path.join(d, "summary.md")
            verdict("ddc-gen", outcome(RED, 101), d, s)
            got = {}
            for n in ("failures", "unfinished_failed", "timing_failed", "build_errors"):
                with open(os.path.join(d, n + ".txt"), encoding="utf-8") as f:
                    got[n] = f.read()
            self.assertEqual(got, {"failures": "new::broken\n", "unfinished_failed": "mep::a\n",
                                   "timing_failed": "", "build_errors": ""})
            with open(s, encoding="utf-8") as f:
                self.assertIn("### ddc-gen: failed", f.read())


class Lists(unittest.TestCase):
    def test_malformed_and_repeated_lines_are_refused(self):
        for bad in ("ddc-gen\n", "ddc-gen a::b\nddc-gen a::b\n"):
            with tempfile.TemporaryDirectory() as d:
                p = os.path.join(d, "l.txt")
                with open(p, "w", encoding="utf-8") as f:
                    f.write("# reason\n" + bad)
                self.assertRaises(ValueError, k.load, p)

    def test_every_entry_names_a_test_that_exists(self):
        """A renamed or deleted test must leave the list too."""
        dirs = {}
        for toml in glob.glob(os.path.join(k.ROOT, "crates", "*", "Cargo.toml")):
            with open(toml, encoding="utf-8") as f:
                dirs[re.search(r'^name = "([^"]+)"', f.read(), re.M)[1]] = os.path.dirname(toml)
        for path in (k.UNFINISHED, k.TIMING):
            for crate, names in k.load(path).items():
                self.assertIn(crate, dirs, path)
                src = ""
                for rs in glob.glob(os.path.join(dirs[crate], "**", "*.rs"), recursive=True):
                    with open(rs, encoding="utf-8") as f:
                        src += f.read()
                for name in names:
                    found = re.search(rf"\bfn {re.escape(name.split('::')[-1])}\(", src)
                    self.assertTrue(found, f"{path}: no test {crate} {name}")


if __name__ == "__main__":
    unittest.main()
