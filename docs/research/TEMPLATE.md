---
citekey: lastname2024word        # same key as in bib/references.bib
title: "Exact title as the API returns it"
authors: ["First Author", "Second Author"]
year: 2024                       # must be >= 2020
venue: "Full venue name"
venue_short: "AIIDE"
doi: "10.xxxx/xxxxx"             # bare DOI, lower case; leave "" only if the paper has none
url: "https://doi.org/10.xxxx/xxxxx"
pillar: 05-info-theory-and-agency
status: seed                     # seed | triaged | experiment-candidate | rejected
verified: "OpenAlex Wxxxxxxxxx, YYYY-MM-DD (title, authors, year, venue, DOI)"
reading: "pass 1 done"           # which reading passes are done, or what is missing
---

# Exact title

> One-line takeaway, in your own words. This line is copied into `index.md`.

## Core mechanism
- 2 or 3 bullets: what the paper actually does.
- Say "per abstract" when you only read the abstract.

## Quantifiable metric / invariant
- The formula, score or invariant the paper measures, written out.
- What that number would be in notatree-uo (an op-log count, a table count, a replay check).

## Mapping to notatree-uo
- Which crate, system or RFC-0006 pillar it touches (A1-A5, B1-B6), and how.
- Or: why RFC-0006 rejects it (for example float GPU physics vs B1/B6). Then set `status: rejected`.

## Falsifiable experiment idea
- One sentence: a headless run on `HeadlessShard` or the SQLite op-log, with a result that could come out wrong.

_Card for human review only. RFC promotion is the owner's decision._
