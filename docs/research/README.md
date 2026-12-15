# Research vault (2020+)

A place to find, read and sort recent papers that bear on notatree-uo's design pillars (RFC-0006).
Cards here are for human review. **Nothing in this folder is an RFC, and no tool here writes to `docs/rfcs/`.**
Turning a card into an RFC is the owner's decision alone.

## Layout

| Path | What it holds |
| --- | --- |
| `index.md` | Master table: citekey, year, venue, pillar, status, one-line takeaway |
| `bib/references.bib` | The single BibTeX source of truth |
| `TEMPLATE.md` | The 1-page Paper Card |
| `01-procedural-worlds/` … `06-minds-and-sifting/` | One card per paper, named `<citekey>.md` |
| `_inbox/` | Unread stubs written by the fetch script |

Pillars: `01-procedural-worlds` (A1 streaming terrain), `02-ecsr-and-deep-time` (A2, B3 op-log and branches),
`03-material-physics` (B1 chemistry), `04-assemblages-and-rp` (B2 actants, collectives, law),
`05-info-theory-and-agency` (B5 agency, emergence), `06-minds-and-sifting` (RFC-0018 minds, chroniclers).

## Discovery

`scripts/research/fetch_papers.py` uses only the Python standard library. OpenAlex is the main source; Semantic Scholar is optional.

```sh
python3 scripts/research/fetch_papers.py --list-pillars
# Candidates for one pillar, newest-first filter, no writes:
python3 scripts/research/fetch_papers.py --pillar 05-info-theory-and-agency --since-year 2020 --limit 5 --format table --dry-run
# Only top venues (AIIDE, EXAG, ICIDS, FDG, IEEE CoG/ToG, AAMAS, ALIFE, DiGRA, NeurIPS/ICLR/ICML, OOPSLA/VLDB/SIGMOD):
python3 scripts/research/fetch_papers.py --pillar all --top-venues-only --format table --dry-run
# Snowball from a known paper: its references plus papers that cite it:
python3 scripts/research/fetch_papers.py --snowball 10.1609/aiide.v17i1.18903 --format table --dry-run
# Write unread stubs to _inbox/ (never to docs/rfcs/):
python3 scripts/research/fetch_papers.py --pillar 06-minds-and-sifting --limit 5 --format cards
# Append new BibTeX entries (deduplicated by DOI and title):
python3 scripts/research/fetch_papers.py --pillar 06-minds-and-sifting --limit 5 --format bib
```

Set `OPENALEX_MAILTO=you@example.org` (or `--mailto`) to use OpenAlex's polite pool, and `S2_API_KEY` for Semantic Scholar.
Every result is deduplicated against `bib/references.bib` by normalized DOI and title, so reruns only show new papers.

Checks:

```sh
python3 scripts/research/test_fetch_papers.py           # offline unit tests (fixtures, temp dirs)
python3 scripts/research/fetch_papers.py --check-vault  # offline: index, bib and cards agree
python3 scripts/research/fetch_papers.py --verify-bib   # live: each DOI still matches title and year in OpenAlex
```

On pull requests that touch `docs/research/` or `scripts/research/`, `.github/workflows/research.yml` runs all three plus the live smoke query on GitHub's runners, which can reach OpenAlex. It is informational, not a land gate.

## Reading protocol (3 passes)

1. **Pass 1, five minutes.** Title, abstract, figures, conclusion. Fill the card's takeaway and core mechanism, and mark what you only took from the abstract. Set `status: triaged`, or `rejected` when RFC-0006 rules it out.
2. **Pass 2, one hour.** Read the method and results. Write down the metric or invariant exactly, with the formula. Decide whether a headless experiment would tell us something. If yes, set `status: experiment-candidate`.
3. **Pass 3, only for candidates.** Rebuild the argument: which assumptions break in our world (integer chemistry, deterministic replay, minds off the tick)? Sharpen the experiment sentence until its result could come out wrong.

Record progress in the card's `reading:` field. A card never grows past one page (about 60 lines); details go in your Zotero notes.

## Zotero and BibTeX

1. In Zotero, install Better BibTeX and set the citation key formula to `auth.lower + year + shorttitle(1,0).lower` so keys match this vault (`khalifa2020pcgrl`).
2. Add papers by DOI (magic wand). Keep the DOI field filled; the scripts dedupe on it.
3. Keep a Zotero collection per pillar. Export the library, or a collection, as Better BibTeX, and merge only new entries into `bib/references.bib`. Never edit an existing key: cards and the index link to it.
4. Going the other way, import `bib/references.bib` into Zotero to get PDFs and notes for the papers already here.
5. After any change, run `--check-vault`, and `--verify-bib` when you have network.

## Adding a paper

1. Find it (discovery above, or by hand) and confirm title, authors, year (2020 or later), venue and DOI against OpenAlex or Semantic Scholar. Don't write a citation from memory.
2. Add the BibTeX entry, copy `TEMPLATE.md` to `<pillar>/<citekey>.md`, add the `index.md` row, run `--check-vault`.

## How the seed set was verified

All 28 seed papers were checked against the OpenAlex works API on 2026-12-14, one DOI at a time: title, author list, year, venue and DOI are copied from the API response, and the OpenAlex id is kept in each entry's `note`.
Two of them (`devlin2021probabilistic`, `clothier2023awash`) have no abstract in OpenAlex; they were read from other sources on 2026-12-15, as their `reading:` field says.

On 2026-12-15, 11 papers that cite seed papers were added the same way: each was found through OpenAlex forward citations (`cites:` filter), and its record was copied from the OpenAlex works API by DOI. Each card's `note` in the bib names the seed it cites. Ten have pass 1 from the abstract; `pitliya2026theory` has no abstract in OpenAlex and stays `seed`.
