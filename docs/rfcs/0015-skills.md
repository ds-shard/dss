# RFC-0015: Skills — Starting Skills, the Skill Window, Locks and Gains of Skills and Stats

- **Status:** Accepted (2026-12-12); phase 2, skill gains from use (§5), 2026-12-16; stat gains and stat locks (§5), 2026-12-17; lore skills, Arms Lore, Stealth and Detecting Hidden from the window (§6), 2026-12-24
- **Amends:** [RFC-0013](0013-character-creation.md) §2 (the starting skills chosen on the screen are kept)
- **Amended by:** [RFC-0016](0016-names-paperdolls-status.md) §4 (`0x34` type `4` is answered with a status bar)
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

- **C→S `0x34`** (10 bytes): `0xEDEDEDED`, type, serial. Type `5` for the player's own serial is answered with the full list. ~~Type `4` (status bar) and other serials are ignored for now.~~ Type `4` (status bar) is answered for the player and for mobiles it can see since [RFC-0016](0016-names-paperdolls-status.md) §4; type `5` for another serial is still ignored.
- **S→C `0x3A` type `0x02`**: every skill, each as id **plus one**, value, base, lock, cap, ended by a `0` id.
- **S→C `0x3A` type `0xDF`**: one skill, id **zero-based**, then the same fields.
- **C→S `0x3A`** (6 bytes): zero-based skill id and lock. An unknown lock byte is a decode error; an id beyond `SKILL_COUNT` is ignored.

Value equals base until there are modifiers. The cap is `SKILL_CAP` (100.0) for every skill.

### 4. Op-log

A lock change is the command `SetSkillLock { mobile, skill, lock }` (`CommandKind` 108). The shard answers it with `0x3A` type `0xDF`.

### 5. Gains from use (phase 2)

Skills rise as they are used, with ModernUO's pre-AOS `SkillCheck` odds, so the shard plays like the classic game.

- **A use** is either *direct*, with a chance the use already rolled (a blow's chance to hit), or a *range* `min..max` in tenths, where the chance grows from nothing at `min` to a sure success at `max` and the outcome is rolled with the gain. A use that was no challenge (a chance of 100 % or more, or a base at or above `max`) and a use below `min` never gain.
- **Who gains**: a living mobile with hits left that is not a creature: players and guests. A creature keeps the skills its spawn rule gives it (RFC-0019).
- **The chance to gain**: always below `10.0`. Above, `((room in the total cap + room under the skill's cap) / 2 + (1 − chance) × (0.5 on success, 0.2 on failure)) / 2`, each room as a share, at least 1 %.
- **The gain**: 1 to 4 tenths below `10.0` (inclusive), else 1, never past `SKILL_CAP`, and only for a skill whose lock is `Up`. With a chance equal to the share of the total cap in use, the first other skill set to `Down` that holds at least the gain gives it up first. The skill then rises only while the total is below `SKILL_TOTAL_CAP` (700.0), so at the total cap a skill rises only as far as another falls.
- **The first uses**: every swing checks Wrestling (direct, with its chance to hit); every blow that lands checks Tactics and Anatomy (range `0..SKILL_CAP`), ModernUO's passive checks. Other skills gain as their fronts land (`docs/design/basic-uo-parity.md`).
- **Op-log**: a gain is the command `GainSkill { mobile, skill, amount, lower }` (`CommandKind` 170). The shard rolls (hashing the serial, the tick and the skill, never a clock); the command carries the outcome and the world applies `Skills::gain`, so a replay never rolls. The shard only issues a gain that changes a skill, so a capped or locked skill never fills the log.
- **Wire**: the player gets `0x3A` type `0xDF` for each skill that moved: the one that rose and one that gave way.
- **Stats**: a use that succeeds may also raise Str, Dex or Int, ModernUO's legacy (pre-ML) stat gain. Each skill feeds each stat by its `StrGain`, `DexGain` and `IntGain` (Wrestling 0.9 Str and 0.1 Dex, Tactics nothing, Anatomy 0.15/0.15/0.7), and a stat it feeds rolls `gain / 33.3`. A stat that rolled waits 10 minutes (`STAT_GAIN_DELAY`, 12 000 ticks) before it rolls again; that wait is shard state, never saved, and starts over when the shard does, as on ModernUO. The stat then gains a point by `Stats::gain`: with a chance equal to the share of `STAT_CAP` (225) in use, or always at the cap, one other stat locked `Down` above `STAT_FLOOR` (10) falls a point first, the lower of the two when both can; the stat rises if it is locked `Up`, below `STAT_MAX` (100) and the sum is below the cap.
- **Stat locks**: the arrows beside Str, Dex and Int in the status gump. The client sends `0xBF` sub `0x1A` (a stat byte, a lock byte, both as `0x3A` numbers them); the shard logs `SetStatLock { mobile, stat, lock }` (`CommandKind` 172), keeps them in the `StatLocks` component (missing means every stat `Up`) and answers with `0xBF` sub `0x19` type `2` (serial, a zero byte, then `Str << 4 | Dex << 2 | Int`), which it also sends after the `0x11` of the player's own status request. A stat rolls to gain only while `Up`; one set to `Down` is what falls to make room.
- **Op-log and wire for stats**: `GainStat { mobile, stat, atrophy }` (`CommandKind` 171), with the same rules as `GainSkill`; the player gets a fresh `0x11` status.

### 6. Skills used from the window: lore, Stealth and Detecting Hidden

A skill the client uses from its window (`0x12` type `0x24`) runs ModernUO's handler for it, and waits the delay that handler returns before the next use. Lore skills size up a being:

- **Anatomy** and **Evaluating Intelligence** answer with a target cursor and a prompt, and read a mobile within 8 tiles that the user sees (ModernUO `Target(8, …)`). The use rolls the skill like any other, `0..100.0` for Anatomy and `0..120.0` for Evaluating Intelligence, so it gains as §5 says; the next use waits 1 second.
- **The reading**: a success reads the target's Str and Dex (Anatomy) or Int (Evaluating Intelligence), each blurred by up to `25 − Anatomy / 4` or `20 − Evaluating Intelligence / 5` points, into one of the client's phrases by tens; from `65.0` Anatomy also reads stamina, and from `76.0` Evaluating Intelligence reads mana, as a share of their maximum. Evaluating Intelligence words a man, a woman and any other being apart. A failure, oneself, an item and an invulnerable NPC get ModernUO's own answers.
- **Arms Lore** studies a weapon or a piece of armor within 2 tiles, on the ground, worn or in a pack, and rolls `0..100.0`. A success tells the item's condition (its material's integrity, in tenths) and how hard a weapon hits (its mean damage in steps of 5 up to 30, worded by kind and by hands) or how well armor protects (its rating in steps of 5 up to 35), counting what the material adds. Fencing weapons pierce, maces bash, blades slash; axes, polearms and staves take the general phrases; a two-handed swing marks a two-handed weapon. The next use waits 1 second.
- **Stealth** (ModernUO before SE) lets a hidden player walk: it needs `80.0` in Hiding and an armor rating (the status bar's) below 26, and rolls from `−20.0` to `80.0`, both ends raised by twice the rating. A success leaves the player hidden with one step for every `10.0` points of Stealth, at least one (`Hide` carries them); a failure, too little Hiding or too much armor show it. Each step spends one; running, riding or a step with none left shows it. The next use waits 10 seconds.
- **Detecting Hidden** searches a spot within 12 tiles, or around the searcher when it picks itself (anyone or anything else finds nothing). It rolls `0..100.0`; every hidden mobile within one tile for every `10.0` points of the skill, half that on a failed roll, is shown (`Reveal`) and told so when the skill, give or take `10.0`, reaches its Hiding, give or take `10.0`. The next use waits 30 seconds, or none when the cursor is cancelled. Traps and the passive check of later eras are left out.
- **Wire**: every answer is a cliloc (`0xC1`, `uo-protocol`), so the client words it in its own language; the prompt and the refusals go to the system line, the reading over the target's head, to the user alone.
- **Op-log**: the reading changes nothing, so only the gain is logged (`GainSkill`). Its margins hash the user, the target, the tick and the skill, never a clock.

## Invariants

1. Each skill id in `Skills` is below `SKILL_COUNT`; `set_skill_lock` refuses others with `UnknownSkill`.
2. `0x3A` full lists count ids from one; single updates count from zero.
3. The skill window shows exactly what `skills_of` returns.
4. A gain moves only a skill set to `Up` (rising) and one set to `Down` (falling); a skill rises only while the total is below `SKILL_TOTAL_CAP`, and only through a logged `GainSkill`.
5. A stat's lock changes only through a logged `SetStatLock`; a stat rises only through a logged `GainStat`, never past `STAT_MAX` nor the sum past `STAT_CAP`, and each stat rolls to gain at most once per `STAT_GAIN_DELAY` while the shard runs.

## Follow-ups

- Max hits, stamina and mana that follow Str, Dex and Int.
- Gains from the uses of later fronts (Healing, Magery, Hiding, crafting…), the anti-macro check and power scrolls (per-skill caps above 100.0).
- Item Identification and Animal Lore from the window (they wait for unidentified items and for a pet gump), and Meditation (it waits for something that spends mana).
- Professions (creation profession other than 0) and race limits on starting skills.
- ~~`0x34` type `4` status bars~~ ([RFC-0016](0016-names-paperdolls-status.md) §4); modifiers that make value differ from base.
