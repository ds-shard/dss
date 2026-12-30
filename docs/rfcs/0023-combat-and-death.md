# RFC-0023: Combat and Death

- **Status:** Accepted (2026-12-19; proposed 2026-12-16)
- **Amends:** [RFC-0005](0005-pol-lessons-for-rhizomatic-ecsr.md) §3 (a corpse's `0x89` is sent before its `0x3C`), [RFC-0014](0014-mobiles-in-view.md) §2 (invariant 2: the living do not all see a ghost), [RFC-0016](0016-names-paperdolls-status.md) §4 (damage and armor on the status bar), [RFC-0019](0019-creatures-that-wander.md) §1 and §3 (the `Creature` component; what a spawn rule holds and counts by)
- **Amended by:** [RFC-0026](0026-people-and-vendors.md) §5 (a healer resurrects a ghost that walks up to it), [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6 and §7 (three knockout charges, then permanent death, instead of ghosts raised at an ankh; Magic Stones, parts and essences as loot), [RFC-0051](0051-threat-and-how-creatures-fight.md) §3–5 (whom a creature fights, when it turns on someone else, and how it chases), [RFC-0053](0053-a-name-is-only-text.md) §3 (§8: a corpse finds its loot by the creature's key), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 and §5 (§3, §6 and §10: damage, dodging and regeneration read substats; the fourth fall starts a countdown), [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §2 (§3 and §9: human aura goes through 90% of armor and magic resistance), [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §2 (§8: what a corpse gives up when it holds bound or numbered items)
- **Owner:** `uo-world` (combat planner, swings, chasing, telling players), `uo-ecsr` (combatant, `Attack`, `Strike`, death), `uo-protocol` (`0x05`, `0xAA`, `0x2F`, `0x6E`, `0x0B`, `0xA1`; `0xAF` and `0x2C` in phase 2; `0xA2` and `0xA3` in phase 3), `uo-db` (storage, `CommandKind` 113 and 114; 115 and 116 in phase 2; 117 for loot; 118 for regeneration)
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

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 and §5, accepted 2026-12-30, not built yet: damage, dodging and regeneration read substats; the fourth fall starts a countdown.

> Amended by [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §2, accepted 2026-12-30, not built yet: human aura goes through 90% of armor and magic resistance.

`combat::Combat` keeps, per fighting mobile, the tick of its next swing. Like the wander planner it is not world state: a restart starts every fighter ready to swing. Each tick it walks the mobiles that have a combatant (a Flecs query on `(Targeting, *)`, sorted by serial), so its cost follows the number of fighters, never the number of mobiles. A mobile swings when:

- it has hits left, and, for a player, is online and in war mode;
- its combatant is in the spatial grid (online), on its facet, within `MELEE_REACH`, with hits left;
- its swing is due. A swing that is due while the target is out of reach waits for it, so a player who closes in strikes at once.

After a swing the next one is due `swing_ticks(stamina, speed)` later: ModernUO's pre-AOS delay, `300000 / ((stamina + 100) × speed)` ticks at 20 Hz, where `speed` is the wielded weapon's (§7), slowed by `SWING_PACE_PERCENT` (50: every swing takes twice as long, so a fight lasts long enough to follow; a shard choice, not parity). Bare hands have speed 50: 3 s at 100 stamina and 6 s at none. Rolls come from a hash of the attacker's serial and the tick, as the wander planner's do:

- **To hit:** `(attack + 50) / (2 × (defend + 50))` in whole skill points, at least 2 %, where each side uses the skill of the weapon it wields (§7), Wrestling (id 43) for bare hands.
- **Damage:** the wielded weapon's range (1 to 8 for bare hands), scaled by Tactics (id 27) as `× (tactics + 50) / 100` and plus `strength / 25`, then halved unless a person (a character or a guest) strikes a creature, as ModernUO's pre-AOS `ComputeDamage` does, and at least 1.

### 4. Creatures fight back, and chase

When a blow lands on a calm creature that has no combatant, the planner makes it attack back (`Attack`). A timid creature never fights; it keeps running (RFC-0020). A creature with a combatant does not wander: the wander planner leaves it alone until the fight ends.

A creature whose combatant is out of reach steps towards it every `RUN_PERIOD` (4 ticks), one `Move` at a time in the straight direction (turn first, like any move). A blocked step just waits for the next one. It gives up (`Attack` with `None`) when its combatant is offline, gone, on another facet or further than `CHASE_RANGE` (12 tiles), and then wanders back towards home as usual. Players keep their combatant until they pick another or it is gone.

> Amended by [RFC-0051](0051-threat-and-how-creatures-fight.md) §3–4: a creature that fights may turn on someone it wants more, and one whose combatant falls or gets away takes the next it sees before it goes home. §5: the chase goes round walls and other fighters, and a badly hurt creature may run for a while.

### 5. What players see

- `0x05` (Attack Request) from the client becomes an `Attack`; the shard answers `0xAA` (Attack OK) with the combatant, or `0` when it was refused.
- On every swing, hit or miss, the attacker's session gets `0x2F` (Swing) and every player who has the attacker in view gets its attack animation, `0x6E`: the wielded weapon's swing for human bodies (§7, 31 wrestle for bare hands), 5 for animals, 4 for monsters (`bodies::BodyKind`: the human and elf bodies by number, other bodies below `0xC8` are monsters, the rest animals). The client turns its own player to face the defender on `0x2F`; a creature in reach that faces elsewhere first turns with a `Move` (`combat::Action::Face`), so others see it face what it hits.
- A hit also plays the struck mobile's flinch for everyone who sees it, `0x6E` action 20 (5 frames) for humans, 7 for animals, 10 (4 frames) for monsters, as ModernUO's `PlayHurtAnimation`, unless the blow kills it.
- **Sounds** (`0x54`, at the mobile's tile, to everyone who sees it) come from `bodies::sounds`, a body table that ModernUO's creatures fill from a base sound: attack `base + 2`, hurt `base + 3`, death `base + 4`. A hit plays the attacker's attack sound and the defender's hurt sound; a creature's miss plays nothing. A body with no attack sound (a person) sounds its weapon instead, as ModernUO's `GetHitAttackSound` and `GetMissAttackSound` do: each weapon in `weapons.rs` carries its pre-AOS hit and miss sounds by kind (axes `0x232`/`0x23A`, maces and staves `0x233`/`0x239`, knives `0x23B`/`0x238`, polearms `0x237`/`0x238`, straight blades `0x237`/`0x23A`, curved blades `0x23B`/`0x23A`, kryss and spears `0x23C`/`0x238`, war fork `0x236`/`0x238`), the hit's on a blow that lands and the miss's on one that misses. ModernUO's fists and people are silent; here a person's bare hands punch (`0x135`, the client's `hit01`) and whiff (`0x238`, `swish01`), and a person grunts at a blow that does not kill: one of `0x14B..=0x14F` for a female body or `0x154..=0x159` for a male one (the client's `foomph*` and `moomph*`). A killing blow plays a death cry instead: one of `0x314..=0x317` for a female body or `0x423..=0x427` for a male one. Grunts and cries are picked from the defender's serial and the tick (the planner's roll, never replayed). Other bodies' bare hands are silent. The table starts with the creatures the shard spawns (the rabbit, the cat and the giant spider); a body not in it is silent.
- The player's own status bar (`0x11`) shows the damage range of what it wields, scaled by Tactics and Strength as a blow is (ModernUO `GetStatusDamage`, not halved).
- A hit sends `0x0B` (Damage, the number over the defender's head) to the attacker and the defender, and `0xA1` (Update Hits) to the defender with its real hits and to everyone else who sees it with hits out of 25, as the status bar hides them (RFC-0016).
- ~~A creature that dies in phase 1 is removed from view (`0x1D`) like any despawn.~~ Since phase 2 (§6) it leaves a corpse, which is sent like any ground item.

### 6. Death (phase 2)

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 and §5, accepted 2026-12-30, not built yet: damage, dodging and regeneration read substats; the fourth fall starts a countdown.

A blow that brings the defender to 0 hits kills it, inside the same `Strike`, so a replay kills it too:

- **A corpse** appears where it fell (`EcsrWorld::kill`): an item with graphic `0x2006` named "corpse of" the mobile, whose amount is the dead body and whose hue is its skin, holding everything it wore (moved in serial order) and everything its backpack held. Hair and beard stay on a ghost, and so does its emptied backpack. A corpse opens with gump `0x09` and cannot be lifted. Players who see the mobile fall get `0xAF` (Death Animation) and then the corpse as a ground item; the dying player's own client is not sent `0xAF`, since ClassicUO ignores it for its own character, and is sent `0x1D` for everything that went into the corpse before the corpse comes.
- **What a corpse wears:** each item the mobile wore, apart from its backpack (and a person's hair and beard, which stay on the ghost), lies in the corpse with the `EquipSlot` it was worn at (`EcsrWorld::corpse_clothing`). Lifting it takes the slot away, so a piece put back is only carried. Whoever is sent a human corpse (a death, a corpse coming into view) also gets `0x89` (Corpse Clothing: each item with its layer plus one, then `0`) and `0x3C` with those items, as ModernUO does, so the client draws them on the body. A creature's corpse is drawn from its body alone and gets neither. When someone lifts a piece, everyone else who sees the corpse gets `0x1D` for it.
- **Decay:** the combat planner keeps each corpse with the tick it fell and, after `CORPSE_DECAY` (6000 ticks, 5 minutes), issues `DecayCorpse { item }` (`CommandKind` 116), which despawns the corpse with what it holds. The planner's list is not saved: after a restart it takes every corpse in the world (`EcsrWorld::corpses`) and gives each a full `CORPSE_DECAY` again.
- **A creature** is despawned after its corpse is made; its rule spawns a new one.
- **Anyone else** (a character or a guest) becomes a ghost: a `Dead { body, hue }` component keeps the living body and hue, the body turns to `0x192` or `0x193` (`0x193` for a female body), hits are 0, war mode is turned off and the ghost wears a new death robe (`0x204E`) on the outer torso. Its own session gets `0x2C` (Death Status, action 2), `0x1D` for each item that went into the corpse and `0x20` with the ghost body. A ghost cannot attack, be attacked or lift. Its combatant and every combatant aimed at it are cleared.
- **Who sees a ghost:** as ModernUO's `Mobile.CanSee`, a ghost sees everyone, and the living see a ghost only while it is in war mode (it manifests). Who saw the mobile die and still sees it gets the ghost through `0x78`; the living get `0x1D` instead, and the new ghost's own player is sent the ghosts around it. A ghost that enters war mode is sent to the living in view (`0x78`) and removed from them when it leaves war mode (`0x1D`); anyone else who sees a mobile change its war mode gets its new stance through `0x77`. Every `0x78`, `0x77` and status request goes through the same check, so a living player never gets a ghost that does not manifest as it walks into view. Everyone who saw the death hears the death cry (`0x54`), ghost or not.
- **Resurrection:** a ghost whose move succeeds within `ANKH_RANGE` (2 tiles) of an ankh (a ground item of the item type `ankh`, placed with RFC-0021's `[[items]]`) is resurrected by `Resurrect { mobile }` (`CommandKind` 115): the body comes back from `Dead`, `Dead` is removed, hits are set to a tenth of the maximum (at least 1) and the robe stays on. Its session gets `0x2C` (action 1) and `0x20`, and `0x1D` for the ghosts around it that do not manifest; others get `0x78`. It needs no NPC and no gump; a healer who resurrects came with [RFC-0026](0026-people-and-vendors.md) §5, and the resurrection gump is still to come.

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §6: a fall that would kill a player takes one of three knockout charges and leaves it `Downed` for 45 s; the fourth is permanent death (`Permadead`), and nobody becomes a ghost or is raised at an ankh. Until RFC-0033's phase 1 lands, the shard still makes ghosts and raises them as above.

### 7. Weapons (phase 3)

A weapon is known by its graphic, as a container is by its gump: `uo-world`'s `weapons.rs` lists the classic melee weapons (swords, axes, polearms, maces, staves, daggers, krysses, spears and forks), both facings of each, with ModernUO's pre-AOS values: the skill (Swordsmanship 40, Mace Fighting 41, Fencing 42), the speed, the damage range and the `0x6E` swing of a human body (slash, thrust or bash, one- or two-handed). The first item on the mobile's one- or two-handed layer that the table knows is its weapon; anything else (a shield, nothing) leaves bare hands: Wrestling, speed 50, 1 to 8, action 31.

The table is not world state and nothing in the op-log names it: the planner reads it when a mobile swings, and the damage it rolled travels in `Strike` as before, so old logs replay unchanged and a later change to a weapon's values never makes a replay diverge. Ranged weapons (bows and crossbows) wait for line of sight and ammunition.

### 8. Loot (2026-12-16)

> Amended by [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §2, accepted 2026-12-30, not built yet: what a corpse gives up when it holds bound or numbered items.

A spawn rule (RFC-0019) can list loot: lines of an item type, a chance in percent and an amount range (`loot = [{ type = "GoldCoin", min = 10, max = 25 }]` in `[[creatures]]`). When `Strike` kills a creature and makes its corpse, the shard finds the creature's rule the way the spawner counts it (home tile, temper, facet, name and body), rolls each line on `mix(corpse ^ tick ^ salt ^ line)` and fills the corpse with one `SpawnItemIn { item_type, container, at, amount, hue }` (`CommandKind` 117) per line that comes up, before anyone is shown the corpse. The command carries the amount and the spot in the corpse gump it rolled, so a replay never rolls (invariant 2). A line whose type the world does not define gives nothing, and a rule changed since the creature spawned gives no loot. The gold coin (`GoldCoin`, graphic `0x0EED`, weightless) is defined by the shard when a rule loots it and the config does not define it. The default undead carry gold: skeletons 10 to 25 coins, zombies 15 to 35.

> Amended by [RFC-0053](0053-a-name-is-only-text.md) §3: the rule is the one with the creature's key, facet and home tile, so a rule that changed since still gives its loot.

A corpse opens with double-click like any container, and what it holds is lifted out as from any container on the ground in reach (RFC-0021); the corpse itself still cannot be lifted. Players' corpses get no loot. Item loot beyond gold (bones, reagents, weapons) waits for those item types; ~~looting rights (who may take from whose corpse) wait for notoriety~~ ([RFC-0027](0027-notoriety-and-guards.md) §3).

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (front 5): creatures drop Magic Stones, parts and essences, not gold. Until RFC-0033's phase 1 lands, the default undead still carry gold.

### 9. Armor (phase 3)

> Amended by [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §2, accepted 2026-12-30, not built yet: human aura goes through 90% of armor and magic resistance.

Armor is known by its graphic too: `armor.rs` lists the classic leather, studded, ringmail, chainmail, bone and plate pieces and the helmets, with ModernUO's pre-AOS armor ratings. A piece covers the slot of the layer it is worn on: neck, gloves, helm, arms, legs (pants) and chest (inner torso or shirt). A blow lands on one slot with ModernUO's odds (neck 7%, hands 7%, arms 14%, head 15%, legs 22%, chest 35%), and the piece there absorbs half its rating plus up to half again; at least 1 damage always gets through. The absorbing happens in the planner with the rest of the roll, so `Strike` still carries the final damage and the op-log is unchanged.

The status bar (`0x11`) shows the armor rating as ModernUO does, each slot's rating weighted by its odds and rounded, and is sent again to the wearer whenever a worn item comes on or off. Shields wait for Parrying; magic and exceptional pieces wait for crafting and loot.

### 10. Regeneration (phase 3)

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 and §5, accepted 2026-12-30, not built yet: damage, dodging and regeneration read substats; the fourth fall starts a countdown.

Hits, stamina and mana come back with time, at ModernUO's rates before Age of Shadows (`RegenRates.cs`): one hit every 11 s (`HITS_PERIOD`, 220 ticks) and one point of stamina every 7 s (`STAM_PERIOD`, 140 ticks) for players and creatures alike, and one point of mana every `7 − 239p/2400 + 19p²/48000` seconds, where `p` is half of Intelligence plus Meditation (id 46) in points: 7 s with neither, 3 s at 50 points, 1 s at 100 and 0.75 s from 120. Armor's penalty and active meditation wait for their fronts.

- **A gain is a command.** `GameCommand::Regenerate { mobile, hits, stam, mana }` (`CommandKind` 118) adds the gains, each capped at its pool's max; it is refused for a ghost. Its actor is `mobile`. One command carries every pool that came due for that mobile on that tick.
- **The planner watches only the weary.** `regen::Regen` keeps, per mobile with a pool below its max, the tick each pool gains its next point; a pool starts its clock when it is found below its max, so its first point comes a full period later. A mobile joins when a command may have lowered its pools or brought it back (`Strike` on the defender, `Resurrect`, `LogIn`) and leaves once full, dead, offline or gone. The clocks are never saved: after a restart the first tick takes every mobile below its max (`EcsrWorld::wearied`) and starts its clocks afresh.
- **What players see.** A hit regained sends `0xA1` like a blow does (exact to its own player, out of 25 to the rest); stamina and mana go only to the mobile's own player, as `0xA3` (Update Stamina) and `0xA2` (Update Mana).

### 11. Creatures from their spawn rules (phase 3)

A spawn rule may say what each of its creatures is made of: `hits`, `str`, `dex`, `int`, `damage = [min, max]` and `skills` by name (`{ wrestling = 7.5, tactics = 7.5 }`, in points). `GameCommand::SpawnCreature` carries it as `stats: Option<CreatureStats>` (`hits`, `Stats`, `DamageRange`, skill ids with values in tenths), so a replay makes the same creature; a rule that names none of it carries `None` and the creature keeps a mobile's defaults (100 hits, attributes of 50, fists, no skills), as before.

- **Born full.** The creature gets its attributes, hits and max hits from `hits`, stamina as much as Dexterity, mana as much as Intelligence, and its skills. Left out of the rule, hits default to Strength, an attribute to 50 and damage to fists' `[1, 8]`.
- **Its own damage.** `Creature` keeps the range. A creature that wields no weapon (§7) swings with bare hands whose damage is that range (`weapons::bare_hands`); Wrestling, speed and swing stay those of fists, and Tactics, Strength, the halving and armor apply as for any blow (§3, §9). The status bar of a player is unchanged.
- **Refused before it appears.** `SpawnCreature` is refused when `hits` is 0, the range is upside down or a skill is past the list or the cap; the config is checked the same way when the shard starts, and an unknown skill name stops it.
- **The default rules** (no `creatures` key in the config) take ModernUO's values, at the middle of its ranges where it has one: a rabbit has 5 hits, Str 8, Dex 32, Int 10 and 7.5 in Wrestling, Tactics and Resisting Spells; a cat 6 hits, Str 9, Dex 35, Int 5, Wrestling 5, Tactics 4 and Resisting Spells 5, both hitting for 1; a skeleton 41 hits, Str 68, Dex 65, Int 28, Wrestling 50, Tactics and Resisting Spells 52.5; a zombie 35 hits, Str 58, Dex 40, Int 33, Wrestling and Tactics 42.5, Resisting Spells 27.5, both undead hitting for 3 to 7. ModernUO gives the animals no mana; here mana is Intelligence for every creature until spells need otherwise.
- **Ranges** (a skeleton with 34 to 48 hits, rolled when it spawns) wait for a creature table; a rule here is one fixed set of values.

### 12. Later in phase 3

Notoriety (who may attack whom, criminals, murderers, looting rights and guards) is RFC-0027.

## Invariants

1. Combat changes the world only through `Attack`, `Strike`, `Resurrect`, `DecayCorpse`, `SpawnItemIn` and `Regenerate` commands applied by `apply_command`; the planners never touch the world.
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
- Ghost speech: the living should read a ghost's words as "OoOoo" unless they know Spirit Speak.
- Pets and followers fighting for their owner.
- Combat in the client's testers (`dss-client`), once the testers can script a fight with a creature.
