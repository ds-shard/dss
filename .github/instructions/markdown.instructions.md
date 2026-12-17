---
applyTo: "**/*.md"
---

# Markdown & Governance Docs Review Bar

- **One owner per fact**: Do not restate crate lists, packet length tables, or RFC rationales across multiple markdown files. Link to the single owner instead.
- **Keep `AGENTS.md` compact**: Root `AGENTS.md` <= 15.4 KiB; per-crate `AGENTS.md` <= 8.8 KiB. Put rationale in `docs/rfcs/`.
- **`CLAUDE.md` is sacred**: Must remain a single line `@AGENTS.md`.
