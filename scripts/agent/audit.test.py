#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Tests for scripts/agent/audit (offline: `gh` is mocked, harnesses are fake programs)."""

import contextlib
import datetime as dt
import importlib.machinery
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import time
import unittest
import warnings
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
HERE = Path(__file__).resolve().parent
loader = importlib.machinery.SourceFileLoader("audit_mod", str(HERE / "audit"))
spec = importlib.util.spec_from_loader("audit_mod", loader)
audit = importlib.util.module_from_spec(spec)
loader.exec_module(audit)

A = "2027-01-04"
D = dt.date.fromisoformat
CONFIG = f"""first_plan = "2027-01"
plan_days_before = 5
stale_days = 5
max_parallel = 2
retry_hours = 12
[[audits]]
id = "{A}"
object = "teste"
"""


def rec(n, expected="2027-01-10", latest="2027-01-20", extra=""):
    return f"""id = "{A}-R{n}"
audit = "{A}"
title = "Recomendação {n}"
action = "Fazer {n}"
acceptance = "Feito {n}"
repo = "dss"
area = "agents-ci"
priority = "P1"
recommended_by = "claude/auditor"
expected_start = {expected}
latest_start = {latest}
{extra}"""


def proposal(expected="2027-02-01", latest="2027-02-10", by="agy/audit-dispatcher", on="2027-01-12", dec=""):
    return (f'[proposal]\nexpected_start = {expected}\nlatest_start = {latest}\nreason = "depende de outra"\n'
            f'by = "{by}"\non = {on}\n{dec}')


def verdict(v="approved", by="claude/auditor", on="2027-01-13"):
    return f'[proposal.decision]\nverdict = "{v}"\nnote = "ok"\nby = "{by}"\non = {on}\n'


def register(*recs, plans=None, config=CONFIG):
    files = {"audit.toml": config}
    for i, text in enumerate(recs, 1):
        files[f"recommendations/{A}-R{i}.toml"] = text
    for month, text in (plans or {}).items():
        files[f"paint/{month}.toml"] = text
    return audit.Register(files)


def issue(n, state="OPEN", assignees=(), updated="2027-01-14T10:00:00Z", reason="", number=None):
    return {"number": number or 100 + n, "title": "x", "body": audit.marker(f"{A}-R{n}"), "state": state,
            "stateReason": reason, "assignees": [{"login": a} for a in assignees], "updatedAt": updated,
            "url": f"https://example.invalid/{100 + n}"}


def kinds(snap):
    return {(a["kind"], a["of"]) for a in snap["alerts"]}


class Rules(unittest.TestCase):
    def bad(self, reg, text):
        self.assertIn(text, "\n".join(audit.check_register(reg)))

    def test_good_register(self):
        plan = f'month = "2027-01"\nprepared_by = "claude/auditor"\nprepared_on = 2026-12-28\nrecommendations = ["{A}-R1"]\n'
        self.assertEqual(audit.check_register(register(rec(1), rec(2, extra=proposal(dec=verdict())),
                                                       plans={"2027-01": plan})), [])

    def test_both_dates_are_required_and_ordered(self):
        self.bad(register(rec(1).replace("expected_start = 2027-01-10\n", "")), "`expected_start` must be a date")
        self.bad(register(rec(1).replace("latest_start = 2027-01-20\n", "")), "`latest_start` must be a date")
        self.bad(register(rec(1, "2027-01-21")), "is after")

    def test_a_second_proposal_does_not_fit(self):
        self.bad(register(rec(1, extra=proposal() + proposal())), "invalid TOML")
        self.bad(register(rec(1, extra=proposal().replace("[proposal]", "[[proposal]]"))), "only once")

    def test_each_team_signs_its_own_part(self):
        self.bad(register(rec(1, extra=proposal(dec=verdict(by="agy/audit-dispatcher")))), "auditor or owner")
        self.bad(register(rec(1, extra=proposal(by="claude/auditor"))), "audit-dispatcher or owner")

    def test_approval_after_the_limit_does_not_count(self):
        self.bad(register(rec(1, extra=proposal(dec=verdict(on="2027-01-21")))), "had lapsed")
        self.bad(register(rec(1, extra=proposal(on="2027-01-21"))), "after the limit")

    def test_plan(self):
        plan = ('month = "2027-01"\nprepared_by = "agy/audit-dispatcher"\nprepared_on = 2027-01-01\n'
                'recommendations = ["nope"]\n[[audits]]\nobject = "x"\nscope = "y"\nstarts_on = 2027-02-01\n')
        reg = register(plans={"2027-01": plan})
        for text in ("auditor or owner", "unknown recommendation nope", "outside the month"):
            self.bad(reg, text)


class History(unittest.TestCase):
    def test_dates_move_only_through_the_proposal(self):
        old = register(rec(1))
        self.assertEqual(audit.check_history(old, register(rec(1, extra=proposal()))), [])
        self.assertIn("once", audit.check_history(old, register(rec(1, latest="2027-01-30")))[0])
        self.assertIn("removed", audit.check_history(old, register())[0])

    def test_proposal_and_decision_are_final(self):
        old = register(rec(1, extra=proposal()))
        self.assertEqual(audit.check_history(old, register(rec(1, extra=proposal(dec=verdict())))), [])
        self.assertIn("only one", audit.check_history(old, register(rec(1, extra=proposal(latest="2027-03-01"))))[0])
        self.assertIn("only one", audit.check_history(old, register(rec(1)))[0])
        old = register(rec(1, extra=proposal(dec=verdict("rejected"))))
        self.assertIn("final", audit.check_history(old, register(rec(1, extra=proposal(dec=verdict()))))[0])


class Monitoring(unittest.TestCase):
    def state(self, today, text=None, iss=None):
        reg = register(text or rec(1))
        self.assertEqual(audit.check_register(reg), [])
        return audit.state_of(reg.recs[f"{A}-R1"], iss, True, D(today), 5)

    def test_states_by_date(self):
        for today, want in (("2027-01-09", "scheduled"), ("2027-01-10", "due"), ("2027-01-20", "due"),
                            ("2027-01-21", "late")):
            self.assertEqual(self.state(today), want, today)

    def test_an_open_issue_nobody_took_is_not_a_start(self):
        self.assertEqual(self.state("2027-01-21", iss=issue(1)), "late")

    def test_states_by_issue(self):
        self.assertEqual(self.state("2027-01-15", iss=issue(1, assignees=["a"])), "running")
        self.assertEqual(self.state("2027-01-19", iss=issue(1, assignees=["a"])), "stalled")
        self.assertEqual(self.state("2027-01-15", iss=issue(1, "CLOSED", reason="COMPLETED")), "done")
        self.assertEqual(self.state("2027-01-15", iss=issue(1, "CLOSED", reason="NOT_PLANNED")), "dropped")

    def test_a_proposal_holds_the_expected_start_but_not_the_limit(self):
        text = rec(1, extra=proposal())
        self.assertEqual(self.state("2027-01-13", text), "proposal")
        self.assertEqual(self.state("2027-01-20", text), "due")
        self.assertEqual(self.state("2027-01-21", text), "late")
        snap = audit.snapshot(register(text), {}, {}, D("2027-01-20"))
        self.assertIn(("proposal", f"{A}-R1"), kinds(snap))

    def test_only_an_approved_proposal_changes_the_dates(self):
        self.assertEqual(self.state("2027-01-21", rec(1, extra=proposal(dec=verdict()))), "scheduled")
        self.assertEqual(self.state("2027-02-11", rec(1, extra=proposal(dec=verdict()))), "late")
        self.assertEqual(self.state("2027-01-21", rec(1, extra=proposal(dec=verdict("rejected")))), "late")

    def test_monthly_plan(self):
        def at(today, **kw):
            return kinds(audit.snapshot(register(rec(1), **kw), {}, {}, D(today)))
        plan = 'month = "2027-01"\nprepared_by = "owner"\nprepared_on = 2026-12-28\nrecommendations = []\n'
        self.assertEqual(at("2026-12-26"), set())
        self.assertEqual(at("2026-12-27"), {("plan-due", "2027-01")})
        self.assertIn(("plan-missing", "2027-01"), at("2027-01-01"))
        self.assertEqual(at("2027-01-05", plans={"2027-01": plan}), {("unplanned", f"{A}-R1")})

    def test_unreadable_issues_are_not_taken_for_unstarted(self):
        with mock.patch.object(audit.board, "run_gh", side_effect=RuntimeError("no access")):
            issues, unreadable = audit.fetch_issues(register(rec(1)).recs)
        snap = audit.snapshot(register(rec(1)), issues, unreadable, D("2027-01-25"))
        self.assertEqual(snap["rows"][0]["state"], "unknown")
        self.assertEqual(audit.to_start(register(rec(1)), snap), [])

    def test_late_goes_first_and_the_ceiling_holds(self):
        reg = register(rec(1), rec(2, "2027-01-02", "2027-01-09"), rec(3), rec(4))
        snap = audit.snapshot(reg, {f"{A}-R4": issue(4, assignees=["a"])}, {}, D("2027-01-15"))
        self.assertEqual([r["id"] for r in audit.to_start(reg, snap)], [f"{A}-R2"])

    def test_publish_comments_only_on_news(self):
        snap = audit.snapshot(register(rec(1)), {}, {}, D("2027-01-21"))
        calls, stored = [], []

        def gh(args, input_text=None):
            calls.append(args[:2])
            if args[:2] == ["issue", "list"]:
                return json.dumps(stored)
            if args[:2] in (["issue", "create"], ["issue", "edit"]):
                stored[:] = [{"number": 9, "body": args[args.index("--body") + 1].replace("\n", "\r\n")}]
            return "url"

        with mock.patch.object(audit.board, "run_gh", side_effect=gh):
            audit.publish(snap)
            self.assertEqual(audit.publish(snap), "unchanged")
            later = audit.snapshot(register(rec(1)), {}, {}, D("2027-01-22"))
            calls.clear()
            self.assertEqual(audit.publish(later), "updated")
            self.assertNotIn(["issue", "comment"], calls)
            audit.publish(audit.snapshot(register(rec(1), rec(2)), {}, {}, D("2027-01-22")))
            self.assertIn(["issue", "comment"], calls)


class InARepo(unittest.TestCase):
    """The commands, over a real git repository with a remote and fake harnesses on PATH."""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name).resolve()
        self.root = self.tmp / "dss"
        self.git(self.tmp, "init", "-q", "--bare", "-b", "main", "origin.git")
        self.git(self.tmp, "clone", "-q", "origin.git", "dss")
        self.git(self.root, "checkout", "-q", "-B", "main")
        self.git(self.root, "config", "user.name", "t")
        self.git(self.root, "config", "user.email", "t@example.invalid")
        self.git(self.root, "config", "commit.gpgsign", "false")
        self.write("audit.toml", CONFIG)
        (self.root / ".gitignore").write_text(".agents/worktrees/\n")
        self.bin = self.tmp / "bin"
        self.bin.mkdir()
        env = mock.patch.dict(os.environ, {"PATH": f"{self.bin}:{os.environ.get('PATH', '/usr/bin:/bin')}", "OUT": str(self.tmp / "ran")})
        env.start()
        self.addCleanup(env.stop)
        # Only the fakes count as installed: a test must never start a real agent.
        only_fakes = mock.patch.object(audit, "installed", side_effect=lambda h: (self.bin / h).exists())
        only_fakes.start()
        self.addCleanup(only_fakes.stop)
        warnings.simplefilter("ignore", ResourceWarning)  # builders outlive the command that starts them
        self.issues, self.calls, self.prs = {}, [], []
        for target, value in (("run_gh", self.gh), ("load_project_meta", self.no_scope)):
            p = mock.patch.object(audit.board, target, side_effect=value)
            p.start()
            self.addCleanup(p.stop)

    def no_scope(self):
        raise audit.board.ScopeError("missing required scopes")

    def git(self, cwd, *args):
        subprocess.run(["git", "-C", str(cwd), *args], check=True, capture_output=True)

    def write(self, path, text):
        p = self.root / audit.DIR / path
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(text, "utf-8")

    def push(self):
        self.git(self.root, "add", "-A")
        self.git(self.root, "commit", "-qm", "x")
        self.git(self.root, "push", "-q", "origin", "main")

    def harness(self, *names):
        for name in names:
            f = self.bin / name
            f.write_text(
                f'#!/bin/sh\nmsg=$(printf "%s" "$2" | tr "\\n" " ")\nprintf "%s %s %s\\n" "{name}" "$PWD" "$msg" >> "$OUT"\n'
            )
            f.chmod(0o755)

    def ran(self, lines=1):
        for _ in range(100):
            text = (self.tmp / "ran").read_text() if (self.tmp / "ran").exists() else ""
            if text.count("\n") >= lines:
                return text
            time.sleep(0.02)
        self.fail(f"harness did not run: {text!r}")

    def gh(self, args, input_text=None):
        self.calls.append(args)
        if args[:2] == ["issue", "list"]:
            return json.dumps(list(self.issues.values()))
        if args[:2] == ["issue", "create"]:
            n = 100 + len(self.issues) + 1
            self.issues[n] = {**issue(1, number=n), "url": f"https://example.invalid/{n}",
                              "body": args[args.index("--body") + 1]}
            return f"https://example.invalid/{n}\n"
        if args[:2] == ["issue", "edit"]:
            flag = "--add-assignee" in args
            self.issues[int(args[2])]["assignees"] = [{"login": "me"}] if flag else []
        if args[:2] == ["pr", "list"]:
            return json.dumps(self.prs)
        return ""

    def run_cmd(self, *argv, today="2027-01-15"):
        args = audit.parser().parse_args(argv)
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            args.func(args, self.root, D(today))
        return out.getvalue()

    def propose(self, today="2027-01-12"):
        return self.run_cmd("propose", f"{A}-R1", "--expected", "2027-02-01", "--latest", "2027-02-10",
                            "--reason", 'espera "x"\\', "--by", "agy/audit-dispatcher", today=today)

    def test_register_propose_decide(self):
        self.run_cmd("new", "--audit", A, "--number", "1", "--title", 'Uma "aspa"', "--action", "a\nb",
                     "--acceptance", "c", "--area", "agents-ci", "--priority", "P1", "--expected", "2027-01-10",
                     "--latest", "2027-01-20", "--by", "claude/auditor")
        self.push()
        self.propose()
        with self.assertRaisesRegex(audit.AuditError, "only one is allowed"):
            self.propose()
        with self.assertRaisesRegex(audit.AuditError, "auditor or owner"):
            self.run_cmd("decide", f"{A}-R1", "approved", "--note", "n", "--by", "agy/audit-dispatcher")
        self.run_cmd("decide", f"{A}-R1", "approved", "--note", "n", "--by", "claude/auditor", today="2027-01-13")
        with self.assertRaisesRegex(audit.AuditError, "already approved"):
            self.run_cmd("decide", f"{A}-R1", "rejected", "--note", "n", "--by", "claude/auditor")
        self.assertIn("1 recommendation(s)", self.run_cmd("check"))
        got = audit.Register(audit.read_files(self.root)).recs[f"{A}-R1"]
        self.assertEqual((got["title"], got["action"], got["proposal"]["reason"]), ('Uma "aspa"', "a\nb", 'espera "x"\\'))

    def test_propose_refuses_late_and_started(self):
        self.write(f"recommendations/{A}-R1.toml", rec(1))
        with self.assertRaisesRegex(audit.AuditError, "has passed"):
            self.propose("2027-01-21")
        self.issues[101] = issue(1, assignees=["me"])
        with self.assertRaisesRegex(audit.AuditError, "already started"):
            self.propose()

    def test_check_sees_a_moved_deadline(self):
        self.write(f"recommendations/{A}-R1.toml", rec(1))
        self.push()
        self.git(self.root, "checkout", "-qb", "x")
        self.write(f"recommendations/{A}-R1.toml", rec(1, latest="2027-03-01"))
        with self.assertRaisesRegex(audit.AuditError, "moves only through"):
            self.run_cmd("check")

    def test_dispatch_starts_what_is_due_and_spreads_harnesses(self):
        self.harness("claude", "agy")
        for n in (1, 2, 3):
            self.write(f"recommendations/{A}-R{n}.toml", rec(n, *(("2027-03-01", "2027-03-02") if n == 3 else ())))
        self.push()
        with mock.patch.object(audit, "alive", return_value=True):
            self.run_cmd("dispatch")
        ran = self.ran(2)
        self.assertIn("claude", ran)
        self.assertIn("agy", ran)
        self.assertIn(f"feat-audit-{A}-r1", ran)
        self.assertEqual(len(self.issues), 2)
        self.assertTrue(all(i["assignees"] for i in self.issues.values()))
        self.assertIn("Nothing to start", self.run_cmd("dispatch"))
        self.assertEqual(len(self.issues), 2)

    def test_dispatch_reads_main_not_the_checkout(self):
        self.harness("claude")
        self.push()
        self.write(f"recommendations/{A}-R1.toml", rec(1))
        self.assertIn("Nothing to start", self.run_cmd("dispatch"))

    def test_no_harness_claims_nothing(self):
        self.write(f"recommendations/{A}-R1.toml", rec(1))
        self.push()
        with self.assertRaisesRegex(audit.AuditError, "installed"):
            self.run_cmd("dispatch")
        self.assertEqual(self.issues, {})

    def test_client_work_opens_in_the_client_checkout(self):
        self.harness("claude")
        self.git(self.tmp, "clone", "-q", "origin.git", "seed")
        self.write(f"recommendations/{A}-R1.toml", rec(1).replace('repo = "dss"', 'repo = "dss-client"'))
        self.push()
        with self.assertRaisesRegex(audit.AuditError, "no dss-client checkout"):
            self.run_cmd("dispatch")
        self.assertEqual(self.issues, {})
        self.git(self.tmp, "clone", "-q", "origin.git", "dss-client")
        self.run_cmd("dispatch")
        self.assertIn(str(self.tmp / "dss-client" / ".agents" / "worktrees"), self.ran())

    def test_tick_wakes_each_team_once_for_its_work(self):
        self.harness("claude", "agy")
        self.write(f"recommendations/{A}-R1.toml", rec(1))
        self.push()
        self.run_cmd("tick")
        ran = self.ran(2)
        self.assertIn("as the auditor", ran.split("agy")[0])
        self.assertIn("as the audit-dispatcher", ran.split("agy")[1])
        self.assertEqual(self.run_cmd("tick").count("already asked"), 2)

    def test_tick_spends_nothing_when_nothing_is_due(self):
        self.push()
        out = self.run_cmd("tick", today="2026-12-01")
        self.assertEqual(out.count("nothing to do"), 2)

    def test_tick_sees_a_builder_that_ended_without_a_pr(self):
        self.harness("claude")
        self.write(f"recommendations/{A}-R1.toml", rec(1))
        self.push()
        self.run_cmd("dispatch")
        self.ran()
        for _ in range(100):
            if "ended" in self.run_cmd("runs"):
                break
            time.sleep(0.02)
        self.assertIn("sem abrir PR", self.run_cmd("tick", "--dry-run"))
        self.prs = [{"number": 7}]
        self.assertNotIn("sem abrir PR", self.run_cmd("tick", "--dry-run"))
        self.assertIn("already started", str(self.assert_fails("start", f"{A}-R1")))
        self.run_cmd("start", f"{A}-R1", "--again")
        self.assertEqual(self.ran(2).count("claude"), 2)

    def assert_fails(self, *argv):
        with self.assertRaises(audit.AuditError) as caught:
            self.run_cmd(*argv)
        return caught.exception

    def test_plan_lists_what_starts_by_the_end_of_the_month(self):
        for n, when in ((1, "2027-01-10"), (2, "2027-02-10"), (3, "2027-03-10")):
            self.write(f"recommendations/{A}-R{n}.toml", rec(n, when, "2027-03-20"))
        self.run_cmd("plan", "2027-02", "--by", "claude/auditor")
        self.assertEqual(audit.Register(audit.read_files(self.root)).plans["2027-02"]["recommendations"],
                         [f"{A}-R1", f"{A}-R2"])


if __name__ == "__main__":
    unittest.main()
