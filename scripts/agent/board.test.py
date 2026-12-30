#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-or-later
"""Unit and HTTP tests for scripts/agent/board (offline, zero network calls)."""

import importlib.machinery
import importlib.util
import json
import os
import sys
import tempfile
import threading
import unittest
import urllib.error
import urllib.request
from unittest import mock

BOARD_PATH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "board")
loader = importlib.machinery.SourceFileLoader("board_mod", BOARD_PATH)
spec = importlib.util.spec_from_loader("board_mod", loader)
board = importlib.util.module_from_spec(spec)
loader.exec_module(board)


def make_meta():
    return {
        "id": "PVT_1",
        "title": "ds-shard",
        "url": "https://github.com/orgs/ds-shard/projects/1",
        "fields": {
            "Status": {
                "id": "F_STATUS",
                "dataType": "SINGLE_SELECT",
                "options": {s: f"OPT_{s}" for s in board.STATUS_ORDER},
                "iterations": [],
            },
            "Priority": {
                "id": "F_PRIO",
                "dataType": "SINGLE_SELECT",
                "options": {
                    "P0 Urgent": "OPT_P0",
                    "P1 High": "OPT_P1",
                    "P2 Medium": "OPT_P2",
                    "P3 Low": "OPT_P3",
                },
                "iterations": [],
            },
            "Area": {
                "id": "F_AREA",
                "dataType": "SINGLE_SELECT",
                "options": {a: f"OPT_{a}" for a in board.AREAS},
                "iterations": [],
            },
            "Kind": {
                "id": "F_KIND",
                "dataType": "SINGLE_SELECT",
                "options": {k: f"OPT_{k}" for k in board.KINDS},
                "iterations": [],
            },
            "RFC": {"id": "F_RFC", "dataType": "TEXT", "options": {}, "iterations": []},
            "Cycle": {
                "id": "F_CYCLE",
                "dataType": "ITERATION",
                "options": {},
                "iterations": [
                    {"id": "IT_1", "title": "Cycle 1", "startDate": "2026-12-15", "duration": 14},
                    {"id": "IT_2", "title": "Cycle 2", "startDate": "2026-12-29", "duration": 14},
                ],
            },
        },
    }


def make_item(**overrides):
    base = {
        "item_id": "ITEM_1",
        "type": "ISSUE",
        "repo": "dss",
        "repo_full": "ds-shard/dss",
        "number": 204,
        "title": "Cyclic regen for Labyrinth floors",
        "state": "OPEN",
        "is_draft": False,
        "head_ref": "",
        "url": "https://github.com/ds-shard/dss/issues/204",
        "assignees": [],
        "labels": ["P1", "area:ecsr-sim", "agent-ready"],
        "status": "Ready",
        "priority": "P1 High",
        "area": "ecsr-sim",
        "kind": "Feature",
        "rfc": "RFC-0040",
        "cycle": "Cycle 1",
    }
    base.update(overrides)
    return base


class TestHelpers(unittest.TestCase):
    def test_parse_ref(self):
        self.assertEqual(board.parse_ref("dss#42"), ("ds-shard/dss", 42, None))
        self.assertEqual(board.parse_ref("dss-client#7"), ("ds-shard/dss-client", 7, None))
        self.assertEqual(board.parse_ref("org/repo#9"), ("org/repo", 9, None))
        self.assertEqual(
            board.parse_ref("https://github.com/ds-shard/dss/pull/15"),
            ("ds-shard/dss", 15, "pr"),
        )
        self.assertEqual(
            board.parse_ref("https://github.com/ds-shard/dss-client/issues/3"),
            ("ds-shard/dss-client", 3, "issue"),
        )
        with self.assertRaises(ValueError):
            board.parse_ref("not-a-ref")

    def test_normalize_status(self):
        self.assertEqual(board.normalize_status("in_progress"), "In Progress")
        self.assertEqual(board.normalize_status("wip"), "In Progress")
        self.assertEqual(board.normalize_status("todo"), "Ready")
        self.assertEqual(board.normalize_status("review"), "In Review")
        self.assertEqual(board.normalize_status("blocked"), "Blocked")
        with self.assertRaises(ValueError):
            board.normalize_status("unknown-state")

    def test_item_sort_key(self):
        a = make_item(number=10, priority="P2 Medium")
        b = make_item(number=5, priority="P0 Urgent")
        c = make_item(number=1, priority="P1 High", repo="dss-client")
        d = make_item(number=2, priority="P1 High", repo="dss")
        ordered = sorted([a, c, b, d], key=board.item_sort_key)
        self.assertEqual([x["number"] for x in ordered], [5, 2, 1, 10])

    def test_parse_worktrees_porcelain(self):
        sample = (
            "worktree /tmp/repo\n"
            "HEAD 1111111\n"
            "branch refs/heads/main\n"
            "\n"
            "worktree /tmp/repo/.agents/worktrees/feat-foo-204\n"
            "HEAD 2222222\n"
            "branch refs/heads/feat/foo-204\n"
            "locked reason\n"
            "\n"
            "worktree /tmp/repo/.claude/worktrees/detached-one\n"
            "HEAD 3333333\n"
            "detached\n"
        )
        wts = board.parse_worktrees_porcelain(sample)
        self.assertEqual(len(wts), 3)
        self.assertFalse(wts[0]["is_linked"])
        self.assertEqual(wts[0]["branch"], "main")
        self.assertTrue(wts[1]["is_linked"])
        self.assertTrue(wts[1]["locked"])
        self.assertEqual(wts[1]["branch"], "feat/foo-204")
        self.assertTrue(wts[2]["is_linked"])
        self.assertEqual(wts[2]["branch"], "(detached)")


class TestBoardStore(unittest.TestCase):
    def test_cache_roundtrip_and_worktree_matching(self):
        with tempfile.TemporaryDirectory() as tmp:
            cache_file = os.path.join(tmp, "board-cache.json")
            with mock.patch.object(board, "discover_worktrees", return_value=[]):
                store = board.BoardStore(cache_path=cache_file)
                store.meta = make_meta()
                store.items = [
                    make_item(number=204, type="ISSUE"),
                    make_item(number=300, type="PULL_REQUEST", head_ref="feat/pr-branch", item_id="ITEM_2"),
                    make_item(number=12, type="ISSUE", item_id="ITEM_3"),
                ]
                store.fetched_at = 1700000000.0
                store.save_cache()

            wts = [
                {"path": "/r/.agents/worktrees/a", "branch": "feat/labyrinth-204-regen", "locked": False, "is_linked": True},
                {"path": "/r/.agents/worktrees/b", "branch": "feat/pr-branch", "locked": True, "is_linked": True},
            ]
            with mock.patch.object(board, "discover_worktrees", return_value=wts):
                reloaded = board.BoardStore(cache_path=cache_file)
                snap = reloaded.snapshot()
                self.assertEqual(snap["fetched_at"], 1700000000.0)
                self.assertEqual(len(snap["items"]), 3)
                by_num = {it["number"]: it for it in snap["items"]}
                self.assertEqual(by_num[204]["worktree"]["branch"], "feat/labyrinth-204-regen")
                self.assertEqual(by_num[300]["worktree"]["branch"], "feat/pr-branch")
                self.assertIsNone(by_num[12]["worktree"])


class TestHttpServer(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.cache_file = os.path.join(self.tmp.name, "cache.json")
        self.wt_patch = mock.patch.object(board, "discover_worktrees", return_value=[])
        self.wt_patch.start()
        self.store = board.BoardStore(cache_path=self.cache_file)
        self.store.meta = make_meta()
        self.store.items = [make_item()]
        self.store.fetched_at = 1700000000.0
        self.store.save_cache()
        self.token = "test-csrf-token-123"
        self.server = board.make_ui_server(self.store, host="127.0.0.1", port=0, csrf_token=self.token)
        self.port = self.server.server_address[1]
        self.base = f"http://127.0.0.1:{self.port}"
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.wt_patch.stop()
        self.tmp.cleanup()

    def _get(self, path):
        with urllib.request.urlopen(self.base + path, timeout=5) as resp:
            return resp.status, resp.read().decode("utf-8"), resp.headers

    def _post(self, path, payload, token=None):
        headers = {"Content-Type": "application/json"}
        if token is not None:
            headers["X-Board-Token"] = token
        req = urllib.request.Request(
            self.base + path,
            data=json.dumps(payload).encode("utf-8"),
            headers=headers,
            method="POST",
        )
        try:
            with urllib.request.urlopen(req, timeout=5) as resp:
                return resp.status, json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as e:
            try:
                return e.code, json.loads(e.read().decode("utf-8"))
            finally:
                e.close()

    def test_index_injects_csrf_token(self):
        code, html, headers = self._get("/")
        self.assertEqual(code, 200)
        self.assertIn("text/html", headers.get("Content-Type", ""))
        self.assertIn(self.token, html)
        self.assertNotIn("{{CSRF_TOKEN}}", html)

    def test_board_endpoint(self):
        code, body, _ = self._get("/api/board")
        self.assertEqual(code, 200)
        data = json.loads(body)
        self.assertEqual(data["owner"], "ds-shard")
        self.assertEqual(len(data["items"]), 1)
        self.assertEqual(data["items"][0]["number"], 204)

    def test_move_requires_csrf_and_updates_cache(self):
        code, err = self._post("/api/move", {"repo": "ds-shard/dss", "number": 204, "status": "In Review"})
        self.assertEqual(code, 403)
        self.assertIn("X-Board-Token", err["error"])

        fake_node = {
            "id": "ISSUE_204",
            "number": 204,
            "title": "x",
            "state": "OPEN",
            "url": "https://github.com/ds-shard/dss/issues/204",
            "assignees": {"nodes": []},
            "labels": {"nodes": [{"name": "blocked"}]},
        }
        with mock.patch.object(board, "fetch_content_node", return_value=("issue", fake_node)), \
             mock.patch.object(board, "set_single_select") as m_set, \
             mock.patch.object(board, "edit_labels") as m_lbl:
            code, data = self._post(
                "/api/move",
                {"repo": "ds-shard/dss", "number": 204, "status": "In Review", "item_id": "ITEM_1"},
                token=self.token,
            )
            self.assertEqual(code, 200)
            self.assertEqual(data["status"], "In Review")
            self.assertNotIn("blocked", data["labels"])
            m_set.assert_called_once()
            m_lbl.assert_called_once()

        reloaded = board.BoardStore(cache_path=self.cache_file)
        self.assertEqual(reloaded.items[0]["status"], "In Review")

    def test_set_and_clear_fields(self):
        fake_node = {
            "id": "ISSUE_204",
            "number": 204,
            "title": "x",
            "state": "OPEN",
            "url": "https://github.com/ds-shard/dss/issues/204",
            "assignees": {"nodes": []},
            "labels": {"nodes": [{"name": "P1"}, {"name": "area:ecsr-sim"}]},
        }
        with mock.patch.object(board, "fetch_content_node", return_value=("issue", fake_node)), \
             mock.patch.object(board, "set_single_select"), \
             mock.patch.object(board, "clear_field") as m_clear, \
             mock.patch.object(board, "edit_labels"):
            code, data = self._post(
                "/api/set",
                {"repo": "ds-shard/dss", "number": 204, "priority": "P0", "rfc": "", "item_id": "ITEM_1"},
                token=self.token,
            )
            self.assertEqual(code, 200)
            self.assertEqual(data["priority"], "P0 Urgent")
            self.assertEqual(data["rfc"], "")
            m_clear.assert_called_once_with(self.store.meta, "ITEM_1", "RFC")

    def test_claim_endpoint(self):
        fake_node = {
            "id": "ISSUE_204",
            "number": 204,
            "title": "x",
            "state": "OPEN",
            "url": "https://github.com/ds-shard/dss/issues/204",
            "assignees": {"nodes": []},
            "labels": {"nodes": [{"name": "blocked"}]},
        }
        with mock.patch.object(board, "fetch_content_node", return_value=("issue", fake_node)), \
             mock.patch.object(board, "run_gh", side_effect=[json.dumps({"login": "alice"}), "", ""]), \
             mock.patch.object(board, "set_single_select"):
            code, data = self._post(
                "/api/claim",
                {"repo": "ds-shard/dss", "number": 204, "item_id": "ITEM_1"},
                token=self.token,
            )
            self.assertEqual(code, 200)
            self.assertEqual(data["status"], "In Progress")
            self.assertIn("alice", data["assignees"])

    def test_new_endpoint(self):
        fake_node = {
            "id": "ISSUE_999",
            "number": 999,
            "title": "New task",
            "state": "OPEN",
            "url": "https://github.com/ds-shard/dss/issues/999",
            "assignees": {"nodes": []},
            "labels": {"nodes": []},
        }
        with mock.patch.object(board, "run_gh", return_value="https://github.com/ds-shard/dss/issues/999\n"), \
             mock.patch.object(board, "fetch_content_node", return_value=("issue", fake_node)), \
             mock.patch.object(board, "ensure_project_item", return_value="ITEM_999"), \
             mock.patch.object(board, "set_single_select"), \
             mock.patch.object(board, "set_text"):
            code, data = self._post(
                "/api/new",
                {"repo": "dss", "title": "New task", "status": "Ready", "priority": "P1", "area": "ecsr-sim", "rfc": "rfc-0042"},
                token=self.token,
            )
            self.assertEqual(code, 200)
            self.assertEqual(data["number"], 999)
            self.assertEqual(data["rfc"], "RFC-0042")
            self.assertEqual(len(self.store.items), 2)

    def test_item_detail_and_comment(self):
        detail = {
            "id": "ISSUE_204",
            "repo_full": "ds-shard/dss",
            "repo": "dss",
            "kind": "issue",
            "number": 204,
            "title": "Cyclic regen",
            "body": "Hello **world**",
            "state": "OPEN",
            "url": "https://github.com/ds-shard/dss/issues/204",
            "created_at": "2026-12-20T00:00:00Z",
            "updated_at": "2026-12-21T00:00:00Z",
            "author": "alice",
            "assignees": [],
            "labels": [],
            "comments": [],
        }
        with mock.patch.object(board, "fetch_item_detail", return_value=detail) as m_det:
            code, body, _ = self._get("/api/item?repo=ds-shard/dss&number=204&kind=issue")
            self.assertEqual(code, 200)
            self.assertEqual(json.loads(body)["body"], "Hello **world**")
            # Cached second call
            self._get("/api/item?repo=ds-shard/dss&number=204&kind=issue")
            self.assertEqual(m_det.call_count, 1)

        with mock.patch.object(board, "do_comment") as m_comment:
            code, data = self._post(
                "/api/comment",
                {"repo": "ds-shard/dss", "number": 204, "kind": "issue", "body": "LGTM"},
                token=self.token,
            )
            self.assertEqual(code, 200)
            self.assertTrue(data["ok"])
            m_comment.assert_called_once_with("ds-shard/dss", 204, "issue", "LGTM")

    def test_new_validates_before_creating_issue(self):
        with mock.patch.object(board, "run_gh") as m_gh:
            code, err = self._post(
                "/api/new",
                {"repo": "dss", "title": "Bad kind", "kind_field": "NotAKind"},
                token=self.token,
            )
            self.assertEqual(code, 400)
            self.assertIn("Unknown kind", err["error"])
            m_gh.assert_not_called()

            code, err = self._post(
                "/api/new",
                {"repo": "dss", "title": "Stale cycle", "cycle": "Old Archived Cycle"},
                token=self.token,
            )
            self.assertEqual(code, 400)
            self.assertIn("Unknown iteration", err["error"])
            m_gh.assert_not_called()

    def test_rejects_invalid_host_header(self):
        req = urllib.request.Request(self.base + "/", headers={"Host": "evil.example:80"})
        try:
            urllib.request.urlopen(req, timeout=5)
            self.fail("Expected HTTP 403 for invalid Host header")
        except urllib.error.HTTPError as e:
            try:
                self.assertEqual(e.code, 403)
            finally:
                e.close()

        req_post = urllib.request.Request(
            self.base + "/api/move",
            data=json.dumps({"repo": "ds-shard/dss", "number": 204, "status": "Ready"}).encode("utf-8"),
            headers={
                "Host": "evil.example:80",
                "Content-Type": "application/json",
                "X-Board-Token": self.token,
            },
            method="POST",
        )
        try:
            urllib.request.urlopen(req_post, timeout=5)
            self.fail("Expected HTTP 403 for invalid Host header on POST")
        except urllib.error.HTTPError as e:
            try:
                self.assertEqual(e.code, 403)
            finally:
                e.close()

    def test_refresh_endpoint(self):
        fresh = [make_item(number=500, title="Fresh item")]
        with mock.patch.object(board, "load_project_meta", return_value=make_meta()), \
             mock.patch.object(board, "fetch_items", return_value=fresh):
            code, data = self._post("/api/refresh", {}, token=self.token)
            self.assertEqual(code, 200)
            self.assertEqual(len(data["items"]), 1)
            self.assertEqual(data["items"][0]["number"], 500)

    def test_roadmap_endpoint(self):
        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, "docs", "rfcs"))
            with open(os.path.join(tmp, "docs", "rfcs", "README.md"), "w", encoding="utf-8") as f:
                f.write("| [0001](0001-core.md) | Core | Accepted |\n")
                f.write("| [0002](0002-future.md) | Future | Suggested |\n")
                f.write("| [0003](0003-orphan.md) | Orphan | Proposed |\n")
            with open(os.path.join(tmp, "docs", "roadmap.toml"), "w", encoding="utf-8") as f:
                f.write(
                    '[github]\ncompleted = [203]\nepics = [241]\n\n'
                    '[[stages]]\n'
                    'id = "pt1"\nshort = "PT1"\nname = "Playtest 1"\ngoal = "Base"\n\n'
                    '[[groups]]\n'
                    'id = "core"\nname = "Core"\n\n'
                    '[[subsystems]]\n'
                    'id = "net"\ngroup = "core"\nname = "Net"\nowner_crates = ["uo-net"]\n\n'
                    '[[subsystems.slices]]\n'
                    'stage = "pt1"\ntitle = "Handshake"\nstate = "done"\nrfcs = [1]\nevidence = ["crates/uo-net/src/lib.rs"]\n\n'
                    '[[subsystems.slices]]\n'
                    'stage = "pt1"\ntitle = "Future"\nstate = "paper"\nrfcs = [2]\nissues = [203, 204, 241]\n'
                )
            self.store.repo_dir = tmp
            code, body, _ = self._get("/api/roadmap")
            self.assertEqual(code, 200)
            data = json.loads(body)
            self.assertEqual(data["summary"]["overall"]["done"], 1)
            self.assertEqual(data["summary"]["overall"]["paper"], 1)
            self.assertEqual(data["summary"]["by_stage"]["pt1"]["pct_done"], 50)
            self.assertEqual(data["summary"]["by_stage"]["pt1"]["issues_done"], 1)
            self.assertEqual(data["summary"]["by_stage"]["pt1"]["issues_total"], 2)
            self.assertEqual(len(data["summary"]["unmapped_rfcs"]), 1)
            self.assertEqual(data["summary"]["unmapped_rfcs"][0]["code"], "RFC-0003")
            future_slice = data["subsystems"][0]["slices"][1]
            self.assertEqual(future_slice["rfc_details"][0]["status"], "Suggested")
            self.assertEqual(future_slice["linked_items"][0]["number"], 204)


if __name__ == "__main__":
    unittest.main()
