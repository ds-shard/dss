# Basic UO Parity

> Reordered by [RFC-0033](../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7: its table says which fronts the Rafdonia vertical slice keeps, adapts, replaces or cuts, and in what priority. The order below is the original, OSI one.

> On 2026-12-30 the owner accepted [RFC-0057](../rfcs/0057-dungeon-and-stone-canon-roadmap.md) to [RFC-0064](../rfcs/0064-raphdonia-districts-economy-and-polities.md), which change most of the fronts. None of it is built, so the table below still says what runs. RFC-0057 §4 says which RFC changes what.

> The list the shard and its client were cut from to play as a basic Ultima Online: fight, heal, grow skills, loot, buy and sell, cast, travel. Each front below became one task and a few small PRs; the table under "Where things stand" says which are done.

- **Owner's word (2026-12-16):** "feature-parity mínimo com o uo básico". Parity is with UO as a game, not with OSI systems the shard does not want (RFC-0017 §4 and §9: the client keeps the classic machinery and assets; shard systems reach it through the server-driven UI when the classic gumps do not fit).
- **Scale:** every front keeps the tick cheap for about 100 players and 1,000 mobiles: planners walk only the entities that are active (fighting, regenerating, casting), never every mobile.
- **Rule for every front:** the world changes only through logged commands (RFC-0008); rolls and timers live in planners that are never saved.

## Where things stand (2026-12-24)

Every front but magic has landed on `main`; paralysis, half of front 12, waits for magic. The RFCs named below own what each front does; this list only says where it stands.

| # | Front | Where it stands |
| :--- | :--- | :--- |
| 1 | Combat feedback | On `main` (#100, #105, #109, #148): sounds, get-hit animations, ghosts seen only by those who may see them, corpse clothing. RFC-0023 §5. |
| 2 | Regeneration and creature hits | On `main` (#99, #106). RFC-0023 §8 and §11. |
| 3 | Skill and stat gains | On `main` (#98, #104, #107). RFC-0015. |
| 4 | Weapons and armor | On `main` (#97, #101, #103). RFC-0023 §7. |
| 5 | Creatures and loot | On `main` (#96, #102). RFC-0019, RFC-0020 §5, RFC-0023 §8. |
| 6 | Gold, the bank and weight | On `main` (#110, #112, #116). RFC-0025. |
| 7 | Human NPCs and vendors | On `main` (#129, #130, #131). RFC-0026. |
| 8 | Targeting and using things | On `main` (#113, #118, #128). RFC-0004 §1.8 (the cursor), RFC-0033 §7. |
| 9 | Magic | Not built. On hold by the owner's word from 2026-12-18 until RFC-0061 was accepted (2026-12-30), which designs it: spells as skills, separate resources, the Tower's schools. Its open questions come first. RFC-0033 §7 replaces the OSI circles with essence actives on the same cast machinery. |
| 10 | Doors, travel, light and weather | On `main` (#111, #125, #126, #127, #135); since 2026-12-25 Britannia's doors, teleporters, moongates and music are gone. RFC-0024. |
| 11 | Notoriety and guards | On `main` (#114). RFC-0027. |
| 12 | Poison and paralysis | Poison on `main` (#134, #137, #141); paralysis waits for front 9. RFC-0029. |
| 13 | Mounts and taming | On `main` (#138, #142, #146). RFC-0032. |
| 14 | Secure trade and parties | On `main` (#133, #139). RFC-0030. |
| 15 | Gathering and crafting | On `main` (#132, #140, #145, #147). RFC-0028. |

What came before the fronts: accounts and characters (RFC-0012, RFC-0013), login and walking with resync, mobiles in view (RFC-0014), names, paperdolls and status bars (RFC-0016), creatures that spawn, wander and notice players (RFC-0019, RFC-0020), items on the ground and containers (RFC-0021), speech, persistence and the op-log (RFC-0008), the capability handshake (RFC-0017 §3), and combat and death (RFC-0023). The Rafdonia vertical slice (RFC-0033) builds on all of it and reclassifies the fronts in its §7.

The client is `dss-client` ([RFC-0042](../rfcs/0042-the-only-client-is-dss-client.md)), a port of ClassicUO that already draws and plays every classic packet. So nearly every gap below is server work; the client's part is its testers (its `testers/`, one per front), which only run on a machine with the EA client data.

Sizes: **S** is one PR, **M** two to four, **L** five or more.

## Fronts, in order of value

### 1. Combat feedback (S–M)

A fight today swings and takes hits, but it is silent and stiff. Delivers:

- the defender's get-hit animation (`0x6E`: action 20 for people, 7 for animals, 10 for monsters);
- sounds (`0x54`): a miss, a hit, the defender's hurt sound and each body's death sound, with a body table for creature sounds (ModernUO `BaseSoundID`: attack `+2`, hurt `+3`, death `+4`) and human sounds by sex;
- creatures turning to face their combatant before they swing;
- ghosts seen only by players in war mode and by other ghosts (RFC-0023 follow-up);
- `0x89` (Corpse Clothing), so other players see what a corpse wears.

Depends on: RFC-0023 phases 1 and 2 (done). Updates RFC-0023 §5.

### 2. Regeneration and creature hits (S)

Without regeneration a hurt character stays hurt until it dies. Delivers hits, stamina and mana regeneration on a planner that walks only mobiles below their maximum (ModernUO pre-AOS rates), stamina spent by running and fighting, `0xA1`/`0xA2`/`0xA3` updates, and creature hits, damage and skills from their spawn rules instead of the default 100.

Depends on: front 1 for nothing; touches RFC-0023 §7 and RFC-0019.

### 3. Skill and stat gains (M)

Skills never move today. Delivers use-based gains (ModernUO's chance by skill and difficulty), the total skill cap and locks already stored by RFC-0015, stat gains from skill use with the stat cap, `0x3A` single-skill updates and `0x11` refreshes. Combat skills (Wrestling, Tactics, then weapon skills) gain first; others gain as their fronts land.

Depends on: front 2 (stat changes refresh vitals). Updates RFC-0015 (phase 2).

### 4. Weapons and armor (M)

Delivers item types with weapon data (skill, speed, damage range, animation, hit and miss sounds) and armor data (rating and layer), the one- and two-handed layers in combat, armor absorbing damage, the armor value on the status bar, and a starter weapon for new characters by their chosen skills.

Depends on: fronts 1 and 3. Updates RFC-0023 §7 and RFC-0021 (item types).

### 5. Creatures and loot (M)

The world has two harmless animals. Delivers a creature table (body, name, hits, damage, skills, temper, sounds), an aggressive temper that attacks players in range (RFC-0020's planner), a few classic monsters and animals by region (orcs, skeletons, wolves, deer, birds), loot tables that fill a corpse with gold and items when the creature dies, and opening and looting corpses.

Depends on: fronts 1 and 2; loot needs front 6's gold.

### 6. Gold, the bank and weight (M)

Delivers gold as stacks with amounts (lift a part of a stack, merge on drop), the gold total and the carried weight on the status bar, weight limits on lifting and walking, and a bank box on the bank layer that opens near a banker.

Depends on: front 7 for the banker; stacks and weight can land first. Designed in RFC-0025.

### 7. Human NPCs and vendors (L)

No human NPCs exist. Delivers NPC mobiles with names, titles and clothes from a table, speech keywords ("vendor buy", "vendor sell", "bank", "balance"), buying (`0x74` price list, `0x24` gump `0x30` with `0x3C`, `0x3B` the player's order), selling (`0x9E`, `0x9F`), a banker, a healer who resurrects ghosts, and vendors restocking on a timer.

Depends on: front 6. Designed in RFC-0026, which keeps what is left (reselling, paid healing) as follow-ups.

### 8. Targeting and using things (M)

Everything that asks "on what?" needs the target cursor. Delivers `0x6C` both ways (request and answer, object or ground, with timeouts), double-click use dispatched by item type, "use skill" (`0x12`), and the first uses: food, bandages with Healing and Anatomy, and the Hiding skill with the hidden flag.

Depends on: front 3 for gains from use.

### 9. Magic (L)

Delivers a spellbook (opening it, its contents), casting (`0x12` and `0xBF` sub `0x1C`), mana and reagents, cast delays and interruption by damage, the Magery skill and resisting spells, effects (`0x70`, `0xC0`) and sounds, and the first circles: Heal, Magic Arrow, Night Sight, Cure, Fireball, Greater Heal, Recall and Mark.

Depends on: fronts 2, 3 and 8. Needs its own RFC.

### 10. A world to walk: doors, travel, light and weather (M)

Delivers the world's decoration (doors, signs, ankhs and teleporters placed from a decoration file through RFC-0021's `[[items]]`), doors that open and close with their sound, teleporter and moongate tiles, global and personal light with day and night (`0x4F`, `0x4E`), season (`0xBC`) and weather (`0x65`), region music (`0x6D`), and speech ranges for whisper, yell and emote.

Depends on: front 8 for double-click use of doors. Lands in [RFC-0024](../rfcs/0024-a-world-to-walk.md): regions, the clock, light and season first.

> Since 2026-12-25 the classic maps are not played: Britannia's doors, teleporters, moongates, regions and music are gone (RFC-0024). Rafdonia's decoration comes with its own land.

### 11. Notoriety and guards (M)

Delivers who may attack whom (innocent, criminal, murderer, attackable), name colors from it, the criminal flag on attacking innocents and on looting, kill counts, and guarded town regions where a guard kills criminals on call ("guards").

Depends on: fronts 5 and 7.

Decided in RFC-0027 (2026-12-17): per-viewer notoriety in the classic packets, crimes for attacking innocents and looting their corpses, murder counts reported at death, guarded areas from `[[guarded]]` (none by default) and guards that come on "guards", kill with one blow and leave. NPCs who call the guards wait for front 7.

### 12. States: poison and paralysis (S–M)

Delivers poison (the status flag, damage over time, cure by spell or potion) and paralysis, with their bar colors (`0x17`).

Depends on: fronts 2 and 9.

Poison decided in RFC-0029 (2026-12-18): a saved poison level, pulses of damage shown like blows, the green bar (`0x17` from `7.0.0.0`, flag `0x04` before), and poison and cure potions. Creatures' poison, bandages that cure and paralysis follow; spells wait for front 9.

### 13. Mounts and taming (L)

Delivers horses and other mounts (the mount layer, riding speed), the Animal Taming skill, and pets that follow, guard and attack on command.

Depends on: fronts 5, 8 and 3.

### 14. Secure trade and parties (M)

Delivers secure trade between two players (`0x6F`) and parties (`0xBF` sub `0x06`), with party chat and shared health bars.

Depends on: front 6 for gold in trades.

### 15. Gathering and crafting (L)

Delivers mining and lumberjacking (a tool targeting a tile, resources per area that refill), and crafting with the classic menu (smithing, tailoring, carpentry) through skill checks.

Depends on: fronts 3, 4 and 8. Designed in RFC-0028.

## Outside the minimum

Houses and boats, guilds, Age of Shadows item properties, special moves, bulletin boards, and anything that only emulates an OSI system the shard replaces (RFC-0017 §4). Tooltips and context menus are in, in the shard's own words (RFC-0010 §3).
