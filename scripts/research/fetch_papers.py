#!/usr/bin/env python3
"""Discover and triage 2020+ papers for the notatree-uo research vault.

Python 3 standard library only. Queries OpenAlex (primary) and, optionally,
the Semantic Scholar Graph API, deduplicates against docs/research/bib/references.bib,
and prints a table, JSON, BibTeX, or stub Paper Cards for docs/research/_inbox/.

Examples:
  scripts/research/fetch_papers.py --pillar 05-info-theory-and-agency --limit 5 --format table --dry-run
  scripts/research/fetch_papers.py --pillar all --format bib --dry-run
  scripts/research/fetch_papers.py --snowball 10.1609/aiide.v17i1.18903 --format table
  scripts/research/fetch_papers.py --pillar 06-minds-and-sifting --format cards   # writes docs/research/_inbox/
  scripts/research/fetch_papers.py --check-vault                                  # offline vault consistency check
  scripts/research/fetch_papers.py --verify-bib --mailto you@example.org          # live DOI/title/year re-check

It never writes under docs/rfcs/: promoting research to an RFC is the owner's decision.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Callable, Iterable

REPO_ROOT = Path(__file__).resolve().parents[2]
RESEARCH_DIR = REPO_ROOT / "docs" / "research"
DEFAULT_BIB = RESEARCH_DIR / "bib" / "references.bib"
DEFAULT_INBOX = RESEARCH_DIR / "_inbox"

OPENALEX = "https://api.openalex.org"
S2 = "https://api.semanticscholar.org/graph/v1"
USER_AGENT = "notatree-uo-research/1.0 (stdlib urllib)"

# Venue fragments (lowercase) used to rank results from the target venues first.
TOP_VENUES = {
    "AIIDE": ["artificial intelligence and interactive digital entertainment", "aiide"],
    "EXAG": ["experimental ai in games", "exag"],
    "ICIDS": ["interactive digital storytelling", "icids"],
    "FDG": ["foundations of digital games"],
    "IEEE CoG": ["conference on games", "computational intelligence and games"],
    "IEEE ToG": ["transactions on games"],
    "AAMAS": ["autonomous agents and multiagent systems", "multi-agent", "multiagent systems", "aamas"],
    "ALIFE": ["artificial life", "alife"],
    "DiGRA": ["digra", "digital games research"],
    "NeurIPS": ["neural information processing systems", "neurips"],
    "ICLR": ["learning representations", "iclr"],
    "ICML": ["international conference on machine learning", "icml"],
    "OOPSLA": ["oopsla", "object-oriented programming"],
    "VLDB": ["vldb", "very large data bases"],
    "SIGMOD": ["sigmod", "management of data"],
}

# Pillar id -> (title, search queries). Ids match the docs/research/ folders.
PILLARS: dict[str, tuple[str, list[str]]] = {
    "01-procedural-worlds": (
        "Procedural worlds",
        [
            "procedural content generation reinforcement learning",
            "wave function collapse constraint solving content generation",
            "quality diversity MAP-Elites procedural content generation",
            "procedural terrain generation streaming chunks",
        ],
    ),
    "02-ecsr-and-deep-time": (
        "ECSR and deep time",
        [
            "entity component system relational game engine",
            "deterministic simulation testing distributed systems",
            "event sourcing operation log replay",
            "incremental view maintenance dataflow",
        ],
    ),
    "03-material-physics": (
        "Material physics",
        [
            "systemic game design emergent gameplay",
            "cellular automata falling sand material simulation game",
            "affordances game objects physics interaction",
            "emergent gameplay physics simulation",
        ],
    ),
    "04-assemblages-and-rp": (
        "Assemblages and role-play",
        [
            "norm emergence multi-agent reinforcement learning institutions",
            "virtual economy multiplayer online game agents",
            "actor-network theory games",
            "role-playing community online game server",
        ],
    ),
    "05-info-theory-and-agency": (
        "Information theory and agency",
        [
            "empowerment intrinsic motivation agents",
            "active inference free energy agents",
            "causal emergence partial information decomposition",
            "surprise entropy player experience games",
        ],
    ),
    "06-minds-and-sifting": (
        "Minds and story sifting",
        [
            "story sifting emergent narrative",
            "generative agents believable behavior simulation",
            "large language model non-player characters games",
            "explainable game AI legibility",
        ],
    ),
}

FORBIDDEN_DIR = REPO_ROOT / "docs" / "rfcs"


# ----------------------------------------------------------------------------- model


@dataclass
class Paper:
    title: str
    year: int | None
    authors: list[str] = field(default_factory=list)
    venue: str = ""
    doi: str = ""
    url: str = ""
    openalex_id: str = ""
    s2_id: str = ""
    cited_by: int = 0
    pillar: str = ""

    @property
    def top_venue(self) -> str:
        v = self.venue.lower()
        for name, frags in TOP_VENUES.items():
            if any(f in v for f in frags):
                return name
        return ""


def normalize_doi(doi: str | None) -> str:
    if not doi:
        return ""
    d = doi.strip().lower()
    d = re.sub(r"^(https?://)?(dx\.)?doi\.org/", "", d)
    d = re.sub(r"^doi:\s*", "", d)
    return d


def normalize_title(title: str | None) -> str:
    if not title:
        return ""
    t = unicodedata.normalize("NFKD", title)
    t = "".join(c for c in t if not unicodedata.combining(c))
    return re.sub(r"[^a-z0-9]+", "", t.lower())


def ascii_slug(text: str) -> str:
    t = unicodedata.normalize("NFKD", text)
    t = "".join(c for c in t if not unicodedata.combining(c))
    return re.sub(r"[^a-z0-9]+", "", t.lower())


STOPWORDS = {"a", "an", "the", "on", "of", "for", "in", "to", "and", "via", "with", "towards", "toward"}


def make_citekey(p: Paper, taken: set[str]) -> str:
    last = ascii_slug(p.authors[0].split()[-1]) if p.authors else "anon"
    words = [ascii_slug(w) for w in re.split(r"[\s:\-]+", p.title)]
    first = next((w for w in words if w and w not in STOPWORDS), "untitled")
    base = f"{last}{p.year or 'nd'}{first}"
    key, n = base, 0
    while key in taken:
        n += 1
        key = f"{base}{chr(ord('a') + n)}"
    taken.add(key)
    return key


# ----------------------------------------------------------------------------- HTTP

Fetcher = Callable[[str, dict], dict]


def http_get_json(url: str, headers: dict, retries: int = 4, sleep: Callable[[float], None] = time.sleep) -> dict:
    """GET a JSON document, backing off on 429 and 5xx (honouring Retry-After)."""
    delay = 1.0
    for attempt in range(retries + 1):
        req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT, **headers})
        try:
            with urllib.request.urlopen(req, timeout=30) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as e:
            if e.code in (429, 500, 502, 503, 504) and attempt < retries:
                retry_after = e.headers.get("Retry-After") if e.headers else None
                wait = float(retry_after) if retry_after and retry_after.isdigit() else delay
                print(f"[fetch] HTTP {e.code}, retrying in {wait:.0f}s ({url})", file=sys.stderr)
                sleep(wait)
                delay = min(delay * 2, 30)
                continue
            raise
        except urllib.error.URLError:
            if attempt < retries:
                sleep(delay)
                delay = min(delay * 2, 30)
                continue
            raise
    raise RuntimeError("unreachable")


# ----------------------------------------------------------------------------- OpenAlex

OA_SELECT = "id,doi,title,publication_year,authorships,primary_location,cited_by_count,referenced_works"


def openalex_to_paper(w: dict, pillar: str = "") -> Paper:
    loc = w.get("primary_location") or {}
    src = loc.get("source") or {}
    authors = [(a.get("author") or {}).get("display_name", "") for a in w.get("authorships") or []]
    doi = normalize_doi(w.get("doi"))
    return Paper(
        title=(w.get("title") or "").strip(),
        year=w.get("publication_year"),
        authors=[a for a in authors if a],
        venue=src.get("display_name") or "",
        doi=doi,
        url=f"https://doi.org/{doi}" if doi else (loc.get("landing_page_url") or w.get("id", "")),
        openalex_id=(w.get("id") or "").rsplit("/", 1)[-1],
        cited_by=w.get("cited_by_count") or 0,
        pillar=pillar,
    )


class OpenAlex:
    def __init__(self, fetch: Fetcher, mailto: str = ""):
        self.fetch = fetch
        self.mailto = mailto

    def _url(self, path: str, params: dict) -> str:
        if self.mailto:
            params = {**params, "mailto": self.mailto}
        return f"{OPENALEX}{path}?{urllib.parse.urlencode(params, safe=':|,')}"

    def search(self, query: str, since_year: int, limit: int) -> list[dict]:
        url = self._url(
            "/works",
            {
                "search": query,
                "filter": f"publication_year:>{since_year - 1}",
                "per_page": min(max(limit, 1), 200),
                "select": OA_SELECT,
            },
        )
        return self.fetch(url, {}).get("results", [])

    def work(self, ident: str) -> dict:
        ident = ident.strip()
        if re.match(r"^(https?://openalex\.org/)?W\d+$", ident, re.I):
            key = ident.rsplit("/", 1)[-1].upper()
        else:
            key = "doi:" + normalize_doi(ident)
        return self.fetch(self._url(f"/works/{key}", {"select": OA_SELECT}), {})

    def by_ids(self, ids: list[str]) -> list[dict]:
        out: list[dict] = []
        for i in range(0, len(ids), 50):
            chunk = "|".join(x.rsplit("/", 1)[-1] for x in ids[i : i + 50])
            url = self._url("/works", {"filter": f"openalex_id:{chunk}", "per_page": 50, "select": OA_SELECT})
            out.extend(self.fetch(url, {}).get("results", []))
        return out

    def citing(self, work_id: str, since_year: int, limit: int) -> list[dict]:
        url = self._url(
            "/works",
            {
                "filter": f"cites:{work_id},publication_year:>{since_year - 1}",
                "sort": "cited_by_count:desc",
                "per_page": min(max(limit, 1), 200),
                "select": OA_SELECT,
            },
        )
        return self.fetch(url, {}).get("results", [])


# ----------------------------------------------------------------------------- Semantic Scholar

S2_FIELDS = "title,year,venue,externalIds,authors,citationCount,url"


def s2_to_paper(p: dict, pillar: str = "") -> Paper:
    ext = p.get("externalIds") or {}
    doi = normalize_doi(ext.get("DOI"))
    arxiv = ext.get("ArXiv")
    url = f"https://doi.org/{doi}" if doi else (f"https://arxiv.org/abs/{arxiv}" if arxiv else p.get("url") or "")
    return Paper(
        title=(p.get("title") or "").strip(),
        year=p.get("year"),
        authors=[a.get("name", "") for a in p.get("authors") or [] if a.get("name")],
        venue=p.get("venue") or "",
        doi=doi,
        url=url,
        s2_id=p.get("paperId") or "",
        cited_by=p.get("citationCount") or 0,
        pillar=pillar,
    )


class SemanticScholar:
    def __init__(self, fetch: Fetcher, api_key: str = ""):
        self.fetch = fetch
        self.headers = {"x-api-key": api_key} if api_key else {}

    def search(self, query: str, since_year: int, limit: int) -> list[dict]:
        params = {"query": query, "year": f"{since_year}-", "limit": min(max(limit, 1), 100), "fields": S2_FIELDS}
        url = f"{S2}/paper/search?{urllib.parse.urlencode(params)}"
        return self.fetch(url, self.headers).get("data", [])

    def snowball(self, ident: str, limit: int) -> list[dict]:
        key = ident if re.match(r"^[0-9a-f]{40}$", ident) else "DOI:" + normalize_doi(ident)
        out: list[dict] = []
        for rel, inner in (("references", "citedPaper"), ("citations", "citingPaper")):
            url = f"{S2}/paper/{urllib.parse.quote(key, safe=':')}/{rel}?fields={S2_FIELDS}&limit={min(limit, 1000)}"
            out.extend(row.get(inner) or {} for row in self.fetch(url, self.headers).get("data", []))
        return out


# ----------------------------------------------------------------------------- BibTeX

BIB_ENTRY_RE = re.compile(r"@(\w+)\s*\{\s*([^,\s]+)\s*,(.*?)\n\}", re.S)
BIB_FIELD_RE = re.compile(r"(\w+)\s*=\s*\{((?:[^{}]|\{[^{}]*\})*)\}", re.S)


def parse_bib(text: str) -> dict[str, dict[str, str]]:
    entries: dict[str, dict[str, str]] = {}
    for m in BIB_ENTRY_RE.finditer(text):
        fields = {k.lower(): re.sub(r"\s+", " ", v.replace("{", "").replace("}", "")).strip() for k, v in BIB_FIELD_RE.findall(m.group(3))}
        fields["_type"] = m.group(1).lower()
        entries[m.group(2)] = fields
    return entries


def load_bib(path: Path) -> dict[str, dict[str, str]]:
    return parse_bib(path.read_text(encoding="utf-8")) if path.exists() else {}


def bib_escape(s: str) -> str:
    return s.replace("&", r"\&").replace("%", r"\%").replace("_", r"\_").replace("#", r"\#")


JOURNAL_RE = re.compile(r"journal|transactions|letters|proceedings of the (national|vldb|acm on)|science|nature|entropy|plos", re.I)


def to_bibtex(p: Paper, key: str) -> str:
    entry_type = "article" if JOURNAL_RE.search(p.venue) else "inproceedings"
    venue_field = "journal" if entry_type == "article" else "booktitle"
    lines = [
        f"@{entry_type}{{{key},",
        f"  title = {{{{{bib_escape(p.title)}}}}},",
        f"  author = {{{' and '.join(bib_escape(a) for a in p.authors)}}},",
        f"  year = {{{p.year}}},",
    ]
    if p.venue:
        lines.append(f"  {venue_field} = {{{bib_escape(p.venue)}}},")
    if p.doi:
        lines.append(f"  doi = {{{p.doi}}},")
    if p.url:
        lines.append(f"  url = {{{p.url}}},")
    if p.openalex_id:
        lines.append(f"  note = {{OpenAlex {p.openalex_id}}},")
    lines.append("}")
    return "\n".join(lines)


# ----------------------------------------------------------------------------- dedupe & ranking


def dedupe(papers: Iterable[Paper], existing: dict[str, dict[str, str]]) -> list[Paper]:
    seen_doi = {normalize_doi(e.get("doi")) for e in existing.values()} - {""}
    seen_title = {normalize_title(e.get("title")) for e in existing.values()} - {""}
    out: list[Paper] = []
    for p in papers:
        d, t = normalize_doi(p.doi), normalize_title(p.title)
        if not t or (d and d in seen_doi) or t in seen_title:
            continue
        seen_title.add(t)
        if d:
            seen_doi.add(d)
        out.append(p)
    return out


def rank(papers: list[Paper]) -> list[Paper]:
    return sorted(papers, key=lambda p: (p.top_venue == "", -(p.cited_by or 0), p.title))


# ----------------------------------------------------------------------------- outputs


def render_table(papers: list[Paper]) -> str:
    rows = ["| year | venue | cites | title | doi/url |", "| --- | --- | --- | --- | --- |"]
    for p in papers:
        venue = p.top_venue or (p.venue[:40] if p.venue else "?")
        rows.append(f"| {p.year} | {venue} | {p.cited_by} | {p.title.replace('|', '/')} | {p.doi or p.url} |")
    return "\n".join(rows)


CARD_STUB = """---
citekey: {key}
title: "{title}"
authors: [{authors}]
year: {year}
venue: "{venue}"
doi: "{doi}"
url: "{url}"
pillar: {pillar}
status: seed
verified: "{source} {ident} (fetched by fetch_papers.py; re-check before promoting)"
---

# {title}

## Core mechanism
- TODO (pass 1: read abstract, figures, conclusion)

## Quantifiable metric / invariant
- TODO

## Mapping to notatree-uo
- TODO

## Falsifiable experiment idea
- TODO (one sentence, headless; do not write an RFC)
"""


def guard_path(path: Path) -> Path:
    resolved = path.resolve()
    if resolved == FORBIDDEN_DIR or FORBIDDEN_DIR in resolved.parents:
        raise SystemExit(f"refusing to write under docs/rfcs/: {path}")
    return resolved


def write_cards(papers: list[Paper], keys: list[str], inbox: Path, dry_run: bool, out=None) -> list[Path]:
    out = out or sys.stdout
    inbox = guard_path(inbox)
    written: list[Path] = []
    for p, key in zip(papers, keys):
        target = guard_path(inbox / f"{key}.md")
        body = CARD_STUB.format(
            key=key,
            title=p.title.replace('"', "'"),
            authors=", ".join(json.dumps(a, ensure_ascii=False) for a in p.authors),
            year=p.year,
            venue=p.venue.replace('"', "'"),
            doi=p.doi,
            url=p.url,
            pillar=p.pillar or "unassigned",
            source="OpenAlex" if p.openalex_id else "SemanticScholar",
            ident=p.openalex_id or p.s2_id,
        )
        if dry_run:
            print(f"[dry-run] would write {target}", file=out)
        elif target.exists():
            print(f"[skip] {target} exists", file=sys.stderr)
            continue
        else:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(body, encoding="utf-8")
        written.append(target)
    return written


# ----------------------------------------------------------------------------- vault check

INDEX_ROW_RE = re.compile(r"^\|\s*\[?`?([a-z0-9]+)`?\]?(?:\([^)]*\))?\s*\|\s*(\d{4})\s*\|", re.M)


def check_vault(research_dir: Path) -> list[str]:
    """Offline consistency: every index citekey is in the bib, has a card, year >= 2020, DOI or URL."""
    problems: list[str] = []
    bib = load_bib(research_dir / "bib" / "references.bib")
    index = (research_dir / "index.md").read_text(encoding="utf-8")
    keys = INDEX_ROW_RE.findall(index)
    if not keys:
        problems.append("index.md has no citekey rows")
    cards = {p.stem: p for p in research_dir.glob("0[1-6]-*/*.md")}
    for key, year in keys:
        e = bib.get(key)
        if e is None:
            problems.append(f"{key}: missing from references.bib")
            continue
        if int(e.get("year", "0")) < 2020 or int(year) < 2020:
            problems.append(f"{key}: year < 2020")
        if e.get("year") != year:
            problems.append(f"{key}: index year {year} != bib year {e.get('year')}")
        if not (e.get("doi") or e.get("url")):
            problems.append(f"{key}: no DOI or URL")
        if key not in cards:
            problems.append(f"{key}: no Paper Card")
    for key in bib:
        if key not in {k for k, _ in keys}:
            problems.append(f"{key}: in references.bib but not in index.md")
    return problems


def verify_bib(entries: dict[str, dict[str, str]], oa: OpenAlex) -> list[str]:
    """Live re-check: each DOI resolves in OpenAlex with the same normalized title and year."""
    problems: list[str] = []
    for key, e in entries.items():
        doi = normalize_doi(e.get("doi"))
        if not doi:
            problems.append(f"{key}: no DOI to verify (check its URL by hand)")
            continue
        try:
            w = oa.work(doi)
        except urllib.error.HTTPError as err:
            problems.append(f"{key}: OpenAlex HTTP {err.code} for doi {doi}")
            continue
        got = openalex_to_paper(w)
        if normalize_title(got.title) != normalize_title(e.get("title")):
            problems.append(f"{key}: title mismatch, OpenAlex has {got.title!r}")
        if str(got.year) != e.get("year"):
            problems.append(f"{key}: year mismatch, OpenAlex has {got.year}")
    return problems


# ----------------------------------------------------------------------------- CLI


def build_parser() -> argparse.ArgumentParser:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--pillar", default="all", help="pillar id (e.g. 05-info-theory-and-agency) or 'all'")
    ap.add_argument("--query", action="append", help="custom query (repeatable); overrides the pillar presets")
    ap.add_argument("--since-year", type=int, default=2020)
    ap.add_argument("--limit", type=int, default=10, help="results kept per run after dedupe and ranking")
    ap.add_argument("--snowball", metavar="DOI|OPENALEX_ID", help="references + forward citations of a seed paper")
    ap.add_argument("--source", choices=["openalex", "s2", "both"], default="openalex")
    ap.add_argument("--format", choices=["json", "table", "bib", "cards"], default="table")
    ap.add_argument("--top-venues-only", action="store_true", help="keep only results from the target venues")
    ap.add_argument("--dry-run", action="store_true", help="never write files; print what would be written")
    ap.add_argument("--bib", type=Path, default=DEFAULT_BIB)
    ap.add_argument("--inbox", type=Path, default=DEFAULT_INBOX)
    ap.add_argument("--mailto", default=os.environ.get("OPENALEX_MAILTO", ""), help="OpenAlex polite-pool email")
    ap.add_argument("--s2-key", default=os.environ.get("S2_API_KEY", ""))
    ap.add_argument("--list-pillars", action="store_true")
    ap.add_argument("--check-vault", action="store_true", help="offline consistency check of docs/research")
    ap.add_argument("--verify-bib", action="store_true", help="live re-check of every bib DOI against OpenAlex")
    return ap


def gather(args: argparse.Namespace, fetch: Fetcher) -> list[Paper]:
    oa = OpenAlex(fetch, args.mailto)
    s2 = SemanticScholar(fetch, args.s2_key)
    papers: list[Paper] = []
    if args.snowball:
        if args.source in ("openalex", "both"):
            seed = oa.work(args.snowball)
            refs = oa.by_ids(seed.get("referenced_works") or [])
            cites = oa.citing(seed["id"].rsplit("/", 1)[-1], args.since_year, max(args.limit * 3, 25))
            papers += [openalex_to_paper(w, "snowball") for w in refs + cites]
        if args.source in ("s2", "both"):
            papers += [s2_to_paper(p, "snowball") for p in s2.snowball(args.snowball, max(args.limit * 3, 25)) if p]
    else:
        pillars = list(PILLARS) if args.pillar == "all" else [args.pillar]
        for pid in pillars:
            if pid not in PILLARS:
                raise SystemExit(f"unknown pillar {pid!r}; use --list-pillars")
            for q in args.query or PILLARS[pid][1]:
                if args.source in ("openalex", "both"):
                    papers += [openalex_to_paper(w, pid) for w in oa.search(q, args.since_year, args.limit * 2)]
                if args.source in ("s2", "both"):
                    papers += [s2_to_paper(p, pid) for p in s2.search(q, args.since_year, args.limit * 2)]
    papers = [p for p in papers if p.year and p.year >= args.since_year and p.title]
    if args.top_venues_only:
        papers = [p for p in papers if p.top_venue]
    return rank(papers)


def main(argv: list[str] | None = None, fetch: Fetcher | None = None, out=None) -> int:
    out = out or sys.stdout
    args = build_parser().parse_args(argv)
    if args.list_pillars:
        for pid, (title, queries) in PILLARS.items():
            print(f"{pid}: {title} — {'; '.join(queries)}", file=out)
        return 0
    if args.check_vault:
        problems = check_vault(args.bib.parent.parent)
        for p in problems:
            print(f"[vault] {p}", file=out)
        print(f"[vault] {'OK' if not problems else f'{len(problems)} problem(s)'}", file=out)
        return 0 if not problems else 1

    if args.verify_bib:
        entries = load_bib(args.bib)
        problems = verify_bib(entries, OpenAlex(fetch or http_get_json, args.mailto))
        for p in problems:
            print(f"[verify] {p}", file=out)
        verdict = "OK" if not problems else f"{len(problems)} problem(s)"
        print(f"[verify] {len(entries)} entries checked against OpenAlex: {verdict}", file=out)
        return 0 if not problems else 1

    existing = load_bib(args.bib)
    papers = dedupe(gather(args, fetch or http_get_json), existing)[: args.limit]
    taken = set(existing)
    keys = [make_citekey(p, taken) for p in papers]

    if args.format == "json":
        json.dump([{"citekey": k, **asdict(p)} for k, p in zip(keys, papers)], out, indent=2, ensure_ascii=False)
        print(file=out)
    elif args.format == "table":
        print(render_table(papers), file=out)
        print(f"\n{len(papers)} new paper(s) after dedupe against {args.bib.name}", file=out)
    elif args.format == "bib":
        text = "\n\n".join(to_bibtex(p, k) for p, k in zip(papers, keys))
        if args.dry_run or not text:
            print(text, file=out)
        else:
            path = guard_path(args.bib)
            path.parent.mkdir(parents=True, exist_ok=True)
            prefix = "" if not path.exists() or path.read_text(encoding="utf-8").endswith("\n") else "\n"
            with path.open("a", encoding="utf-8") as f:
                f.write(f"{prefix}\n{text}\n")
            print(f"appended {len(papers)} entr(y/ies) to {path}", file=out)
    elif args.format == "cards":
        written = write_cards(papers, keys, args.inbox, args.dry_run, out)
        print(f"{len(written)} card(s) {'planned' if args.dry_run else 'written'} in {args.inbox}", file=out)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (urllib.error.URLError, TimeoutError) as err:
        print(f"[fetch] network error: {err}. Check that api.openalex.org / api.semanticscholar.org are reachable.", file=sys.stderr)
        sys.exit(2)
