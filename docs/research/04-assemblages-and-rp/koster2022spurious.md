---
citekey: koster2022spurious
title: "Spurious normativity enhances learning of compliance and enforcement behavior in artificial agents"
authors: ["Raphaël Köster", "Dylan Hadfield-Menell", "Richard Everett", "Laura Weidinger", "Gillian K. Hadfield", "Joel Z. Leibo"]
year: 2022
venue: "Proceedings of the National Academy of Sciences"
venue_short: "PNAS"
doi: "10.1073/pnas.2106028118"
url: "https://doi.org/10.1073/pnas.2106028118"
pillar: 04-assemblages-and-rp
status: triaged
verified: "OpenAlex W4205912589, 2026-12-14 (title, authors, year, venue, DOI)"
reading: "pass 1 done"
---

# Spurious normativity enhances learning of compliance and enforcement behavior in artificial agents

> Arbitrary 'silly rules' that agents enforce with sanctions make groups learn compliance and enforcement faster, which helps them keep the rules that matter.

## Core mechanism
- Multi-agent RL where some rules matter (a poisonous berry) and some are arbitrary taboos.
- Agents sanction violators; sanctions are public, so enforcement itself is learned.
- Adding spurious rules raises enforcement practice and overall compliance.

## Quantifiable metric / invariant
- Compliance rate, sanction rate and rate of correct sanctions over episodes.
- Observable here: share of breaches of a charter that are followed by a logged sanction command.

## Mapping to notatree-uo
- B2 law as physical entities: a charter item plus sanction commands is a norm. Tests whether arbitrary guild customs strengthen enforcement of real ones.
- Fits collectives in `docs/design/social-world.md` §4 (roles carry duties).

## Falsifiable experiment idea
- In a seeded guild, adding one arbitrary custom with sanctions raises the share of theft that gets sanctioned, compared with the same guild without it.

_Card for human review only. RFC promotion is the owner's decision._
