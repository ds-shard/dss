# RFC-0023: Combat and Death

- **Status:** Proposed (2026-12-16)
- **Owner:** `uo-world` (combat planner, swings, chasing, telling players), `uo-ecsr` (combatant, `Attack`, `Strike`, death), `uo-protocol` (`0x05`, `0xAA`, `0x2F`, `0x6E`, `0x0B`, `0xA1`; `0xAF` and `0x2C` in phase 2; `0xA2` and `0xA3` in phase 3), `uo-db` (storage, `CommandKind` 113 and 114; 115 and 116 in phase 2; 117 in phase 3)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0014 (mobiles in view), RFC-0015 (skills), RFC-0016 (hidden hits), RFC-0019 (creatures, spawn rules), RFC-0020 (tempers, the planner pattern)

## Context

The MVP (RFC-0017, RFCs 0012 to 0021) left combat out: a player can toggle war mode (`0x72`) and nothing else happens. Creatures wander and the timid ones run (RFC-0020), but nothing can hurt anything, and RFC-0019's follow-ups already wait on it ("combat and death; a dead creature makes its rule spawn another"). Combat is also the first system where two mobiles act on each other every second or two, so it has to stay cheap at the shard's target of about 100 players and 1,000 mobiles.

The rule that shaped RFC-0019 and RFC-0020 holds here: the world changes only through logged commands, and whatever decides those commands (a swing timer, a dice roll, a creature's choice to fight back) is planner state that is never saved, logged or replayed.

## Decision

The work lands in three phases. Phase 1 is attacking and losing hits; phase 2 is death, ghosts, corpses and resurrection; phase 3 is what makes a fight feel like UO's (weapons, regeneration, skill gains, notoriety). Each phase is one or two PRs and updates this RFC if it changes a decision.

### 1. The combatant is a relation

A mobile's combatant is the exclusive pair `(Targeting, target)` that RFC-0001 already defines and snapshots already store. It is world state: saved, logged as facts and rewound, so a mind or the chronicler can read who is fighting whom. A mobile has at most one combatant; despawning the target removes the pair (Flecs cleans up pairs whose target is deleted, live and in replay alike).

`GameCommand::Attack { mobile, target: Option<Serial> }` (`CommandKind` 113) sets the combatant, or clears it with `None`. It is refused (`Failed`) when the target is the mobile itself, is not a mobile in the world or has no hits left. Its actor is `mobile`.

### 2. A blow is a command that carries its damage

`GameCommand::Strike { attacker, defender, damage }` (`CommandKind` 114) takes `damage` hits from `defender`. It is refused when either mobile is gone, the attacker has no hits left, they stand on different facets or more than `MELEE_REACH` (1 tile, Chebyshev) apart, or the defender has no hits left. The dice are rolled by the planner and the result travels in the command, so a replay re-runs the same blow with no randomness of its own (RFC-0008 invariant 2). Its actor is `attacker`.

In phase 1 a mobile that is not a creature (a character or a guest) never drops below 1 hit and a creature that reaches 0 hits is despawned: its spawn rule brings a new one on its next top-up. Phase 2 replaces both with death (§6): the blow that leaves 0 hits kills, inside the same `Strike`.

A miss changes nothing in the world, so it is not a command: the attacker swings, and only the players who see it are told.

### 3. The combat planner

`combat::Combat` keeps, per fighting mobile, the tick of its next swing. Like the wander planner it is not world state: a restart starts every fighter ready to swing. Each tick it walks the mobiles that have a combatant (a Flecs query on `(Targeting, *)`, sorted by serial), so its cost follows the number of fighters, never the number of mobiles. A mobile swings when:

- it has hits left, and, for a player, is online and in war mode;
- its combatant is in the spatial grid (online), on its facet, within `MELEE_REACH`, with hits left;
- its swing is due. A swing that is due while the target is out of reach waits for it, so a player who closes in strikes at once.

After a swing the next one is due `swing_ticks(stamina)` later: `6000 / (stamina + 100)` ticks at 20 Hz, 1.5 s at 100 stamina and 3 s at none, which is ModernUO's pre-AOS formula for bare hands (speed 50). Rolls come from a hash of the attacker's serial and the tick, as the wander planner's do:

- **To hit:** `(attack + 50) / (2 × (defend + 50))` in whole skill points, at least 2 %, where both are the Wrestling skill (id 43) until weapons choose their own skill in phase 3.
- **Damage:** 1 to 8 (ModernUO's fists), scaled by Tactics (id 27) as `× (tactics + 50) / 100` and plus `strength / 25`, at least 1.

### 4. Creatures fight back, and chase

When a blow lands on a calm creature that has no combatant, the planner makes it attack back (`Attack`). A timid creature never fights; it keeps running (RFC-0020). A creature with a combatant does not wander: the wander planner leaves it alone until the fight ends.

A creature whose combatant is out of reach steps towards it every `RUN_PERIOD` (4 ticks), one `Move` at a time in the straight direction (turn first, like any move). A blocked step just waits for the next one. It gives up (`Attack` with `None`) when its combatant is offline, gone, on another facet or further than `CHASE_RANGE` (12 tiles), and then wanders back towards home as usual. Players keep their combatant until they pick another or it is gone.

### 5. What players see

- `0x05` (Attack Request) from the client becomes an `Attack`; the shard answers `0xAA` (Attack OK) with the combatant, or `0` when it was refused.
- On every swing, hit or miss, the attacker's session gets `0x2F` (Swing) and every player who has the attacker in view gets its attack animation, `0x6E`: action 31 (wrestle) for human bodies, 5 for animals, 4 for monsters (`bodies::BodyKind`: the human and elf bodies by number, other bodies below `0xC8` are monsters, the rest animals). The client turns its own player to face the defender on `0x2F`; a creature in reach that faces elsewhere first turns with a `Move` (`combat::Action::Face`), so others see it face what it hits.
- A hit also plays the struck mobile's flinch for everyone who sees it, `0x6E` action 20 (5 frames) for humans, 7 for animals, 10 (4 frames) for monsters, as ModernUO's `PlayHurtAnimation`, unless the blow kills it.
- **Sounds** (`0x54`, at the mobile's tile, to everyone who sees it) come from `bodies::sounds`, a body table that ModernUO's creatures fill from a base sound: attack `base + 2`, hurt `base + 3`, death `base + 4`. A hit plays the attacker's attack sound and the defender's hurt sound; a miss plays nothing. Bare hands have no sound of their own, and people have no attack or hurt sound, so a fistfight is silent until someone dies: a person's death cry is one of `0x314..=0x317` for a female body or `0x423..=0x427` for a male one, picked from the defender's serial and the tick (the planner's roll, never replayed). The table starts with the creatures the shard spawns (the rabbit and the cat); a body not in it is silent.
- A hit sends `0x0B` (Damage, the number over the defender's head) to the attacker and the defender, and `0xA1` (Update Hits) to the defender with its real hits and to everyone else who sees it with hits out of 25, as the status bar hides them (RFC-0016).
- A creature that dies in phase 1 is removed from view (`0x1D`) like any despawn.

### 6. Death (phase 2)

A blow that brings the defender to 0 hits kills it, inside the same `Strike`, so a replay kills it too:

- **A corpse** appears where it fell (`EcsrWorld::kill`): an item with graphic `0x2006` named "corpse of" the mobile, whose amount is the dead body and whose hue is its skin, holding everything it wore (moved in serial order) and everything its backpack held. Hair and beard stay on a ghost, and so does its emptied backpack. A corpse opens with gump `0x09` and cannot be lifted. Players who see the mobile fall get `0xAF` (Death Animation) and then the corpse as a ground item; the dying player's own client is not sent `0xAF`, since ClassicUO ignores it for its own character. `0x89` (Corpse Clothing) is left out: it only names worn items the client already knows from `0x3C`, so it waits for corpse contents in view.
- **Decay:** the combat planner keeps each corpse with the tick it fell and, after `CORPSE_DECAY` (6000 ticks, 5 minutes), issues `DecayCorpse { item }` (`CommandKind` 116), which despawns the corpse with what it holds. The planner's list is not saved: after a restart it takes every corpse in the world (`EcsrWorld::corpses`) and gives each a full `CORPSE_DECAY` again.
- **A creature** is despawned after its corpse is made; its rule spawns a new one.
- **Anyone else** (a character or a guest) becomes a ghost: a `Dead { body, hue }` component keeps the living body and hue, the body turns to `0x192` or `0x193` (`0x193` for a female body), hits are 0, war mode is turned off and the ghost wears a new death robe (`0x204E`) on the outer torso. Its own session gets `0x2C` (Death Status, action 2), `0x1D` for each item that went into the corpse and `0x20` with the ghost body; everyone else sees the ghost through `0x78`. A ghost cannot attack, be attacked or lift. Its combatant and every combatant aimed at it are cleared.
- **Resurrection:** a ghost whose move succeeds within `ANKH_RANGE` (2 tiles) of an ankh (a ground item of the item type `ankh`, placed with RFC-0021's `[[items]]`) is resurrected by `Resurrect { mobile }` (`CommandKind` 115): the body comes back from `Dead`, `Dead` is removed, hits are set to a tenth of the maximum (at least 1) and the robe stays on. Its session gets `0x2C` (action 1) and `0x20`; others get `0x78`. It needs no NPC and no gump; a healer and the resurrection gump come later.

### 7. Phase 3

Weapons (an item on the one- or two-handed layer picks the skill, speed, damage and animation), armor, regeneration (§8), skill gains from fighting, notoriety (who may attack whom, criminals, guards), weapon sounds, and creatures made from their spawn rules (§9) instead of the default 100 hits. Each lands as its own PR and adds its section here.

### 8. Regeneration (phase 3)

Hits, stamina and mana come back with time, at ModernUO's rates before Age of Shadows (`RegenRates.cs`): one hit every 11 s (`HITS_PERIOD`, 220 ticks) and one point of stamina every 7 s (`STAM_PERIOD`, 140 ticks) for players and creatures alike, and one point of mana every `7 − 239p/2400 + 19p²/48000` seconds, where `p` is half of Intelligence plus Meditation (id 46) in points: 7 s with neither, 3 s at 50 points, 1 s at 100 and 0.75 s from 120. Armor's penalty and active meditation wait for their fronts.

- **A gain is a command.** `GameCommand::Regenerate { mobile, hits, stam, mana }` (`CommandKind` 117) adds the gains, each capped at its pool's max; it is refused for a ghost. Its actor is `mobile`. One command carries every pool that came due for that mobile on that tick.
- **The planner watches only the weary.** `regen::Regen` keeps, per mobile with a pool below its max, the tick each pool gains its next point; a pool starts its clock when it is found below its max, so its first point comes a full period later. A mobile joins when a command may have lowered its pools or brought it back (`Strike` on the defender, `Resurrect`, `LogIn`) and leaves once full, dead, offline or gone. The clocks are never saved: after a restart the first tick takes every mobile below its max (`EcsrWorld::wearied`) and starts its clocks afresh.
- **What players see.** A hit regained sends `0xA1` like a blow does (exact to its own player, out of 25 to the rest); stamina and mana go only to the mobile's own player, as `0xA3` (Update Stamina) and `0xA2` (Update Mana).

### 9. Creatures from their spawn rules (phase 3)

A spawn rule may say what each of its creatures is made of: `hits`, `str`, `dex`, `int`, `damage = [min, max]` and `skills` by name (`{ wrestling = 7.5, tactics = 7.5 }`, in points). `GameCommand::SpawnCreature` carries it as `stats: Option<CreatureStats>` (`hits`, `Stats`, `DamageRange`, skill ids with values in tenths), so a replay makes the same creature; a rule that names none of it carries `None` and the creature keeps a mobile's defaults (100 hits, attributes of 50, fists, no skills), as before.

- **Born full.** The creature gets its attributes, hits and max hits from `hits`, stamina as much as Dexterity, mana as much as Intelligence, and its skills. Left out of the rule, hits default to Strength, an attribute to 50 and damage to fists' `[1, 8]`.
- **Its own damage.** `Creature` keeps the range; the combat roll takes a number in it in place of fists' 1 to 8, then scales it by Tactics and adds Strength as for anyone (§3). Weapons will do the same for players.
- **Refused before it appears.** `SpawnCreature` is refused when `hits` is 0, the range is upside down or a skill is past the list or the cap; the config is checked the same way when the shard starts, and an unknown skill name stops it.
- **The default rules** (no `creatures` key in the config) are ModernUO's animals: a rabbit has 5 hits, Str 8, Dex 32, Int 10 and 7.5 in Wrestling, Tactics and Resisting Spells; a cat has 6 hits, Str 9, Dex 35, Int 5, Wrestling 5, Tactics 4 and Resisting Spells 5. Both hit for 1 before scaling. ModernUO gives them no mana; here mana is Intelligence for every creature until spells need otherwise.
- **Ranges** (a rabbit with 4 to 6 hits) and a table of creature kinds are left to the creature front that adds aggressive creatures and loot; a rule here is one fixed set of values.

## Invariants

1. Combat changes the world only through `Attack`, `Strike`, `Resurrect`, `DecayCorpse` and `Regenerate` commands applied by `apply_command`; the planners never touch the world.
2. Command replay re-runs them and reaches the same world; no roll happens during a replay.
3. The combat planner's work each tick is proportional to the mobiles that have a combatant, and the regeneration planner's to the mobiles below their max.
4. A creature with a combatant never wanders; a timid creature never fights.

## Alternatives rejected

- **Rolling the dice inside `Strike`.** The command would need a seeded random source that a replay recreates exactly, and any change to the formula would make old logs diverge. Carrying the damage keeps old logs valid when the formulas change.
- **Logging misses as commands.** A miss changes nothing; logging it would add a row per swing for nothing a replay needs.
- **A Flecs system that swings every tick.** Its damage would be facts with no command behind them, which RFC-0008 rules out (the same reason RFC-0019 gave for walking).
- **Keeping the combatant only in the planner.** It is part of the story the world tells (who attacked whom) and costs one pair per fighter.

## Follow-ups

- Line-of-sight checks for melee once ranged weapons arrive.
- Ghost visibility: in UO only ghosts and players in war mode see ghosts.
- `0x89` (Corpse Clothing) once corpse contents are sent with `0x3C`, so other players see what a corpse wears.
- Pets and followers fighting for their owner.
- Combat in the client's testers (`notatree-cuo`), once the testers can script a fight with a creature.
