# RFC-0023: Combat and Death

- **Status:** Proposed (2026-12-16)
- **Owner:** `uo-world` (combat planner, swings, chasing, telling players), `uo-ecsr` (combatant, `Attack`, `Strike`, death), `uo-protocol` (`0x05`, `0xAA`, `0x2F`, `0x6E`, `0x0B`, `0xA1`; death packets in phase 2), `uo-db` (storage, `CommandKind` 113 and 114)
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

In phase 1 a mobile that is not a creature (a character or a guest) never drops below 1 hit and a creature that reaches 0 hits is despawned: its spawn rule brings a new one on its next top-up. Phase 2 replaces both with death (§6).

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
- On every swing, hit or miss, the attacker's session gets `0x2F` (Swing) and every player who has the attacker in view gets its attack animation, `0x6E`: action 31 (wrestle) for human bodies, 5 for animals, 4 for monsters, told apart by body range until a body table exists.
- A hit sends `0x0B` (Damage, the number over the defender's head) to the attacker and the defender, and `0xA1` (Update Hits) to the defender with its real hits and to everyone else who sees it with hits out of 25, as the status bar hides them (RFC-0016).
- A creature that dies in phase 1 is removed from view (`0x1D`) like any despawn.

### 6. Death (phase 2)

A blow that brings the defender to 0 hits kills it, inside the same `Strike`, so a replay kills it too:

- **A corpse** appears where it fell: an item with graphic `0x2006` whose amount is the dead body, named after the mobile, holding everything it wore and carried (a player's backpack stays on the ghost, emptied into the corpse). Players who see it get the corpse with `0x89` (Corpse Clothing) and `0xAF` (Death Animation) for the mobile that fell. Corpses decay after `CORPSE_DECAY` (5 minutes), through a planner that issues the despawn as a command.
- **A creature** is despawned; its rule spawns a new one.
- **A player** becomes a ghost: a `Dead { body, hue }` component keeps the living body, the body turns to `0x192` or `0x193` (male or female ghost), the character wears a death robe, and its session gets `0x2C` (Death Status). A ghost cannot attack, be attacked, lift or drop. Its combatant and every combatant aimed at it are cleared.
- **Resurrection:** a ghost that steps within 2 tiles of an ankh (any ground item of the item type `ankh`, placed with RFC-0021's `[[items]]`) is resurrected by a `Resurrect` command: the body and hue come back from `Dead`, hits are set to a tenth of the maximum, and the robe stays on. It needs no NPC and no gump; a healer and the resurrection gump come later.

Phase 2 settles the details in its own PR and updates this section.

### 7. Phase 3

Weapons (an item on the one- or two-handed layer picks the skill, speed, damage and animation), armor, regeneration of hits and stamina, skill gains from fighting, notoriety (who may attack whom, criminals, guards), sounds, and hits for creatures from their spawn rules instead of the default 100.

## Invariants

1. Combat changes the world only through `Attack` and `Strike` commands applied by `apply_command`; the planner never touches the world.
2. Command replay re-runs them and reaches the same world; no roll happens during a replay.
3. The planner's work each tick is proportional to the mobiles that have a combatant.
4. A creature with a combatant never wanders; a timid creature never fights.

## Alternatives rejected

- **Rolling the dice inside `Strike`.** The command would need a seeded random source that a replay recreates exactly, and any change to the formula would make old logs diverge. Carrying the damage keeps old logs valid when the formulas change.
- **Logging misses as commands.** A miss changes nothing; logging it would add a row per swing for nothing a replay needs.
- **A Flecs system that swings every tick.** Its damage would be facts with no command behind them, which RFC-0008 rules out (the same reason RFC-0019 gave for walking).
- **Keeping the combatant only in the planner.** It is part of the story the world tells (who attacked whom) and costs one pair per fighter.

## Follow-ups

- Line-of-sight checks for melee once ranged weapons arrive.
- Ghost visibility: in UO only ghosts and players in war mode see ghosts.
- Pets and followers fighting for their owner.
- Combat in the client's testers (`notatree-cuo`), once the testers can script a fight with a creature.
