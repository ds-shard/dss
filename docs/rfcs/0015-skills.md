# RFC-0015: Skills, Phase 1 — Starting Skills, the Skill Window and Locks

- **Status:** Accepted (2026-12-12)
- **Owner:** `uo-ecsr` (`Skills`), `uo-world` (starting skills, `0x34` / `0x3A`), `uo-protocol` (`0x34`, `0x3A`), `uo-db` (storage)
- **Depends on:** RFC-0013 (character creation), RFC-0008 (op-log)

## Context

The creation screen sends three or four starting skills, and the shard dropped them. ClassicUO asks for the player's skills with `0x34` type `5` right after `0x55` (Login Complete) and the skill window stays empty until a `0x3A` answers. Locks changed in that window (`0x3A` from the client) were ignored.

## Decision

### 1. The `Skills` component

- `Skills` holds one `SkillValue { base, lock }` per skill, `SKILL_COUNT` (58) of them, indexed by the zero-based skill id. Values are in tenths (`500` is `50.0`).
- A mobile without its own `Skills` inherits its prefab's, or all zero and `Up` (guests, NPCs).
- Storage writes only the skills that differ from zero and `Up`, by id; the lock is stored by name. An unknown id, a repeated id or an unknown lock name fails to load.

### 2. Starting skills

`appearance::settle_look` keeps the screen's skills only when the screen could have sent them, as ModernUO checks: ids below `SKILL_COUNT`, values from 1 to 50, no id twice, and a total of 100 (three skills) or 120 (four). Zero-value entries are dropped first. Anything else creates the character with no skills, not a refusal: the character still gets made. `CharacterLook::skills` carries them into `CreateCharacter`; a look logged before this RFC replays with none.

### 3. Wire

- **C→S `0x34`** (10 bytes): `0xEDEDEDED`, type, serial. Type `5` for the player's own serial is answered with the full list. Type `4` (status bar) and other serials are ignored for now.
- **S→C `0x3A` type `0x02`**: every skill, each as id **plus one**, value, base, lock, cap, ended by a `0` id.
- **S→C `0x3A` type `0xDF`**: one skill, id **zero-based**, then the same fields.
- **C→S `0x3A`** (6 bytes): zero-based skill id and lock. An unknown lock byte is a decode error; an id beyond `SKILL_COUNT` is ignored.

Value equals base until there are modifiers. The cap is `SKILL_CAP` (100.0) for every skill.

### 4. Op-log

A lock change is the command `SetSkillLock { mobile, skill, lock }` (`CommandKind` 108). The shard answers it with `0x3A` type `0xDF`.

## Invariants

1. Each skill id in `Skills` is below `SKILL_COUNT`; `set_skill_lock` refuses others with `UnknownSkill`.
2. `0x3A` full lists count ids from one; single updates count from zero.
3. The skill window shows exactly what `skills_of` returns.

## Follow-ups

- Skill gain on use (phase 2), honoring locks, the total cap (700.0) and per-skill caps.
- Professions (creation profession other than 0) and race limits on starting skills.
- `0x34` type `4` status bars; modifiers that make value differ from base.
