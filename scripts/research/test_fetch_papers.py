#!/usr/bin/env python3
"""Offline tests for fetch_papers.py: every HTTP call is served from fixtures/.

Run: python3 scripts/research/test_fetch_papers.py
Every file the tests write goes into a tempfile.TemporaryDirectory().
"""

from __future__ import annotations

import io
import json
import shutil
import sys
import tempfile
import unittest
import urllib.error
import urllib.parse
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.dont_write_bytecode = True

import fetch_papers as fp  # noqa: E402

FIXTURES = HERE / "fixtures"


def load(name: str) -> dict:
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))


class FakeFetch:
    """Routes URLs to fixtures and records every call; never touches the network."""

    def __init__(self):
        self.calls: list[str] = []

    def __call__(self, url: str, headers: dict) -> dict:
        self.calls.append(url)
        q = urllib.parse.parse_qs(urllib.parse.urlparse(url).query)
        if url.startswith(fp.S2):
            return load("s2_search.json") if "/paper/search" in url else {"data": []}
        if "/works/" in url:
            return load("openalex_seed.json")
        flt = q.get("filter", [""])[0]
        if flt.startswith("openalex_id:"):
            return load("openalex_refs.json")
        if flt.startswith("cites:"):
            return load("openalex_citing.json")
        return load("openalex_search.json")


class Workspace(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.bib = self.root / "bib" / "references.bib"
        self.bib.parent.mkdir(parents=True)
        shutil.copy(FIXTURES / "existing.bib", self.bib)
        self.inbox = self.root / "_inbox"

    def tearDown(self):
        self.tmp.cleanup()

    def run_cli(self, *argv: str, fetch=None) -> tuple[int, str]:
        out = io.StringIO()
        code = fp.main(["--bib", str(self.bib), "--inbox", str(self.inbox), *argv], fetch=fetch or FakeFetch(), out=out)
        return code, out.getvalue()


class Normalization(unittest.TestCase):
    def test_doi_forms_normalize_to_one_key(self):
        for raw in ("https://doi.org/10.1000/ABC", "http://dx.doi.org/10.1000/abc", "doi:10.1000/abc", " 10.1000/Abc "):
            self.assertEqual(fp.normalize_doi(raw), "10.1000/abc")
        self.assertEqual(fp.normalize_doi(None), "")

    def test_title_normalization_ignores_case_accents_and_punctuation(self):
        self.assertEqual(fp.normalize_title("Émergence: A  Test!"), fp.normalize_title("emergence a test"))

    def test_citekeys_are_ascii_and_unique(self):
        p = fp.Paper(title="The Essence of Entity Component System", year=2026, authors=["Anisha Tasnim"])
        taken: set[str] = set()
        self.assertEqual(fp.make_citekey(p, taken), "tasnim2026essence")
        self.assertEqual(fp.make_citekey(p, taken), "tasnim2026essenceb")
        q = fp.Paper(title="Spurious normativity", year=2022, authors=["Raphaël Köster"])
        self.assertEqual(fp.make_citekey(q, set()), "koster2022spurious")


class Parsing(unittest.TestCase):
    def test_openalex_work_maps_to_paper(self):
        w = load("openalex_search.json")["results"][0]
        p = fp.openalex_to_paper(w, "05-info-theory-and-agency")
        self.assertEqual(p.doi, "10.1609/aiide.v99i1.0001")
        self.assertEqual(p.authors, ["Ada Example", "Bruno Sample"])
        self.assertEqual(p.openalex_id, "W1000000001")
        self.assertEqual(p.top_venue, "AIIDE")

    def test_s2_paper_without_doi_falls_back_to_arxiv_url(self):
        p = fp.s2_to_paper(load("s2_search.json")["data"][0])
        self.assertEqual(p.doi, "")
        self.assertEqual(p.url, "https://arxiv.org/abs/2201.00001")
        self.assertEqual(p.top_venue, "AAMAS")

    def test_bib_roundtrip_keeps_doi_title_and_year(self):
        p = fp.Paper(title="Under_score & Co", year=2024, authors=["A B", "C D"], venue="IEEE Transactions on Games", doi="10.1/x")
        entries = fp.parse_bib(fp.to_bibtex(p, "b2024under"))
        e = entries["b2024under"]
        self.assertEqual(e["_type"], "article")
        self.assertEqual(e["doi"], "10.1/x")
        self.assertEqual(e["year"], "2024")
        self.assertEqual(fp.normalize_title(e["title"].replace("\\", "")), fp.normalize_title(p.title))


class Dedupe(unittest.TestCase):
    def test_drops_bib_duplicates_by_doi_and_by_title(self):
        existing = fp.parse_bib((FIXTURES / "existing.bib").read_text())
        a = fp.Paper(title="New", year=2022, doi="10.9/new")
        by_doi = fp.Paper(title="Renamed Title", year=2021, doi="https://doi.org/10.1000/ALREADY.IN.BIB")
        by_title = fp.Paper(title="A paper already in the bib!", year=2021)
        twin = fp.Paper(title="NEW", year=2022)
        self.assertEqual(fp.dedupe([a, by_doi, by_title, twin], existing), [a])


class Cli(Workspace):
    def test_table_dry_run_filters_years_and_dedupes(self):
        code, out = self.run_cli("--pillar", "05-info-theory-and-agency", "--limit", "5", "--format", "table", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("Empowerment as a Shard Health Metric", out)
        self.assertNotIn("Already In The Bib", out)
        self.assertNotIn("Before The Cutoff", out)
        self.assertIn("1 new paper(s)", out)

    def test_every_pillar_preset_is_queried(self):
        fetch = FakeFetch()
        self.run_cli("--pillar", "all", "--format", "json", fetch=fetch)
        expected = sum(len(q) for _, q in fp.PILLARS.values())
        self.assertEqual(len(fetch.calls), expected)
        filters = [urllib.parse.parse_qs(urllib.parse.urlparse(c).query)["filter"][0] for c in fetch.calls]
        self.assertTrue(all(f == "publication_year:>2019" for f in filters), filters)

    def test_mailto_reaches_openalex(self):
        fetch = FakeFetch()
        self.run_cli("--pillar", "01-procedural-worlds", "--mailto", "me@example.org", fetch=fetch)
        self.assertTrue(all("mailto=me%40example.org" in c for c in fetch.calls))

    def test_unknown_pillar_is_an_error(self):
        with self.assertRaises(SystemExit):
            self.run_cli("--pillar", "07-nope")

    def test_bib_dry_run_does_not_write(self):
        before = self.bib.read_text()
        code, out = self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "bib", "--dry-run")
        self.assertEqual(code, 0)
        self.assertIn("@inproceedings{example2023empowerment,", out)
        self.assertEqual(self.bib.read_text(), before)

    def test_bib_append_is_idempotent(self):
        self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "bib")
        once = self.bib.read_text()
        self.assertIn("example2023empowerment", once)
        self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "bib")
        self.assertEqual(self.bib.read_text(), once)

    def test_cards_go_to_the_inbox(self):
        code, _ = self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "cards")
        self.assertEqual(code, 0)
        card = self.inbox / "example2023empowerment.md"
        self.assertTrue(card.exists())
        text = card.read_text()
        self.assertIn("status: seed", text)
        self.assertIn("pillar: 05-info-theory-and-agency", text)

    def test_cards_dry_run_writes_nothing(self):
        _, out = self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "cards", "--dry-run")
        self.assertIn("[dry-run] would write", out)
        self.assertFalse(self.inbox.exists())

    def test_never_writes_under_docs_rfcs(self):
        with self.assertRaises(SystemExit):
            fp.guard_path(fp.FORBIDDEN_DIR / "9999-x.md")
        with self.assertRaises(SystemExit):
            self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "cards", "--inbox", str(fp.FORBIDDEN_DIR))

    def test_snowball_collects_references_and_citations(self):
        fetch = FakeFetch()
        code, out = self.run_cli("--snowball", "10.1609/aiide.v17i1.18903", "--format", "table", fetch=fetch)
        self.assertEqual(code, 0)
        self.assertIn("A Referenced Sifting Paper", out)
        self.assertIn("A Citing Chronicler Paper", out)
        self.assertTrue(any("/works/doi:10.1609/aiide.v17i1.18903" in c for c in fetch.calls))
        filters = [urllib.parse.parse_qs(urllib.parse.urlparse(c).query).get("filter", [""])[0] for c in fetch.calls]
        self.assertIn("cites:W2000000000,publication_year:>2019", filters)

    def test_semantic_scholar_source(self):
        fetch = FakeFetch()
        code, out = self.run_cli("--pillar", "06-minds-and-sifting", "--source", "s2", "--format", "json", fetch=fetch)
        self.assertEqual(code, 0)
        rows = json.loads(out)
        self.assertEqual(rows[0]["title"], "Active Inference NPCs on a Budget")
        self.assertTrue(all(c.startswith(fp.S2) for c in fetch.calls))

    def test_top_venues_only(self):
        _, out = self.run_cli("--pillar", "05-info-theory-and-agency", "--format", "json", "--top-venues-only")
        self.assertEqual([r["title"] for r in json.loads(out)], ["Empowerment as a Shard Health Metric"])


class Backoff(unittest.TestCase):
    def test_retries_429_with_retry_after_then_raises(self):
        waits: list[float] = []

        def boom(req, timeout):
            raise urllib.error.HTTPError(req.full_url, 429, "slow down", {"Retry-After": "3"}, None)

        orig = fp.urllib.request.urlopen
        fp.urllib.request.urlopen = boom
        try:
            with self.assertRaises(urllib.error.HTTPError):
                fp.http_get_json("https://api.openalex.org/works", {}, retries=2, sleep=waits.append)
        finally:
            fp.urllib.request.urlopen = orig
        self.assertEqual(waits, [3.0, 3.0])


class Vault(unittest.TestCase):
    def make_vault(self, root: Path, *, card: bool = True, year: str = "2022") -> None:
        (root / "bib").mkdir(parents=True)
        (root / "bib" / "references.bib").write_text(
            f"@article{{doe{year}thing,\n  title = {{{{Thing}}}},\n  author = {{Jo Doe}},\n  year = {{{year}}},\n  doi = {{10.1/t}},\n}}\n"
        )
        (root / "index.md").write_text(f"| citekey | year |\n| --- | --- |\n| [`doe{year}thing`](01-procedural-worlds/doe{year}thing.md) | {year} |\n")
        if card:
            (root / "01-procedural-worlds").mkdir()
            (root / "01-procedural-worlds" / f"doe{year}thing.md").write_text("card")

    def test_consistent_vault_passes(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_vault(Path(d))
            self.assertEqual(fp.check_vault(Path(d)), [])

    def test_missing_card_and_old_year_are_reported(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_vault(Path(d), card=False, year="2019")
            problems = fp.check_vault(Path(d))
            self.assertTrue(any("no Paper Card" in p for p in problems))
            self.assertTrue(any("year < 2020" in p for p in problems))

    def test_verify_bib_flags_title_mismatch(self):
        class OA:
            def work(self, doi):
                return {"id": "https://openalex.org/W1", "doi": doi, "title": "Other", "publication_year": 2022}

        problems = fp.verify_bib({"k": {"title": "Thing", "year": "2022", "doi": "10.1/t"}}, OA())
        self.assertEqual(len(problems), 1)
        self.assertIn("title mismatch", problems[0])


if __name__ == "__main__":
    unittest.main(verbosity=2)
