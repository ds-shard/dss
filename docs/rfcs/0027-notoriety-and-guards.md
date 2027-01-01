# RFC-0027: Notoriety and Guards

- **Status:** Accepted (2026-12-19; proposed 2026-12-17)
- **Amends:** [RFC-0016](0016-names-paperdolls-status.md) §2 (a clicked mobile's name color is computed for its viewer), [RFC-0020](0020-reflexes.md) §1 (a fourth temper, `Guard`)
- **Amended by:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 and invariant 5 (guards and automatic notoriety only in Rafdonia), [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3 (§3: a party loots without crime a member who lets it), [RFC-0038](0038-knowledge-gossip-and-names.md) §6 and §8 (§1, §3, §4, §6 and invariant 1: a crime is known only to those who saw it), [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4 (§3: breaking into a building is a crime), [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §3 (§1 to §6: the law of nobles, legal duels, the explorer's oath, and recorded or magical testimony against looters)
- **Owner:** `uo-world` (the law planner, guards, per-viewer notoriety in packets), `uo-ecsr` (`Murders`, `Temper::Guard`, `CountMurder`, `DespawnCreature`), `uo-db` (storage, `CommandKind` 200 and 201), `uo-server` (`[[guarded]]`)
- **Depends on:** RFC-0008 (op-log, command replay), RFC-0014 (mobiles in view), RFC-0019 (creatures), RFC-0020 (tempers, the planner pattern), RFC-0023 (combat and death)

## Context

Since RFC-0023 anyone can attack anyone, and every name shows blue: the notoriety byte the classic packets carry (`0x78`, `0x77`, `0x22`) and the name color of a click (`0x09` answered with `0x1C`/`0xAE`) came from a stored `WarMode.notoriety` that nothing ever changed. Basic UO needs the opposite: attacking an innocent makes you a criminal (gray) whom anyone may attack, killing innocents makes you a murderer (red) after five counts, and in town a shout of "guards" brings a guard that kills the criminal (front 11 of `docs/design/basic-uo-parity.md`).

The rules follow ModernUO's pre-AOS ones (`NotorietyHandlers.MobileNotoriety`, `GuardedRegion`, `BaseGuard`), without guilds, factions, pets, stealing or beneficial acts.

## Decision

> Amended by [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §3 (§1 to §6), accepted 2026-12-30, not built yet: the law of nobles, legal duels, the explorer's oath, and recorded or magical testimony against looters.

### 1. Notoriety is computed per viewer

> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) §8: steps 1 and 2 read what the viewer saw, not what happened nor what it was told. A person is red to whoever saw one murder by them, and gray to whoever saw their crime.

How a mobile looks depends on who looks: someone who attacked you is gray to you alone. So the shard no longer reads `WarMode.notoriety` for those bytes (it still holds the `Invulnerable` base of a person the shard plays, RFC-0026 §1); every packet with a notoriety byte or a name color is built for its viewer by `Law::notoriety(world, viewer, target, tick)`, in this order:

1. **Murderer (red):** a person with 5 murders or more, or an aggressive creature (RFC-0020), as OSI shows evil monsters.
2. **Criminal (gray):** a mobile whose crime is fresh (§3).
3. **Attackable (gray):** a creature whose body is not human (animals, monsters).
4. **Attackable (gray), to this viewer only:** the target attacked the viewer, or the viewer attacked the target without crime, and that attack has not run out (§3).
5. **Innocent (blue):** everyone else, guards included.

`0x78` (MobileIncoming), `0x77` (MobileMoving), `0x22` (MoveAck) and the name over a clicked mobile use it. When a mobile's standing changes (it becomes or stops being a criminal or a murderer, a fight begins or runs out), the shard redraws it with `0x77` for everyone who sees it, its own player included (ClassicUO takes only the notoriety and flags from a `0x77` about the player itself).

### 2. The murder count is world state

`Murders { count }` is an instance-owned component on a mobile: saved, logged as facts and rewound. Only `GameCommand::CountMurder { murderer, victim }` (`CommandKind` 200) raises it, by one; the planner decides who counts, the command carries the result. Its actor is `murderer`. The count never decays yet (a follow-up).

Everything else in this RFC is planner state, like RFC-0023's swing clocks: never saved or logged, and a restart forgives every crime and ends every fight.

### 3. The law planner

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) invariant 5: a crime on a labyrinth floor makes nobody criminal in Rafdonia without physical proof (a claim record, a witness or a Fragment Stone's reading).
>
> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) §8: a claim record charges its subject, and makes nobody a criminal in anyone's eyes. The planner keeps who saw each crime, and a corpse is free to loot for whoever saw a crime or a murder by its owner.

`law::Law` keeps, by serial:

- **Criminals:** the tick each one's crime runs out, 2 minutes (`CRIMINAL_TICKS`, 2,400 ticks) after its last crime.
- **Attacks:** for each pair (attacker, defender), when it runs out (2 minutes after its last blow, `AGGRESSION_TICKS`) and whether it was a crime.
- **Corpses:** who may loot each person's corpse without crime.
- **Guard windows:** the tick until which guards can be called on someone for a crime in town, 15 seconds (`GUARD_CALL_TICKS`).

Only a person (a character, not a creature) commits crimes. Two acts are crimes:

- **Attacking someone innocent to you** (step 5 above): choosing them as combatant (`0x05` accepted) and each swing at them. Each swing renews the attack. Fighting back against your attacker is no crime, since they are gray to you.
- **Lifting anything out of the corpse of a person who died innocent**, unless it is your own, or you were fighting them when they died.

> Amended by [RFC-0043](0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3: nor when you are in the party of someone who lets it loot their corpse.

> Amended by [RFC-0040](0040-declarative-dungeons-and-procedural-regeneration.md) §4: a third act is a crime, striking a wall of one of the city's buildings inside a guarded area.

A crime makes its doer a criminal (`You've committed a criminal act!!` the first time) for 2 minutes from the last one. Every tick the planner drops what ran out and the shard redraws whoever changed.

### 4. Murders are counted at death

> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) §6 and *Built so far*: the count is world truth and colors nobody. Whoever saw the murder remembers it, and the murderer reads `You have committed murder!`.

When a person dies, every person whose criminal attack on the victim had not run out gets a `CountMurder`, as if the victim reported them all (ModernUO asks the victim with a gump; the gump is a follow-up). The murderer reads `You have been reported for murder!`, and at the fifth `You are now known as a murderer!`. The victim's fights end with its death, and the corpse remembers whether its owner died innocent and who was fighting it.

### 5. Guarded areas

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §7 (front 11): guards and notoriety work only in Rafdonia; no guard answers on the labyrinth floors. The areas are those the config lists: with no key a shard guards nowhere, for Britain is not played (RFC-0033 §1).

`ShardConfig::guarded` lists rectangles of a facet (`GuardedArea`, `x2` and `y2` excluded, as ModernUO's regions). `uo-server` reads them from `[[guarded]]` tables; with none it guards nowhere.

A crime committed while the doer or the victim stands in a guarded area opens the doer's guard window (`Guards can now be called on you!`, renewed by each crime) and its end says `Guards can no longer be called on you.`. A murderer who walks into a guarded area reads `Guards can now be called on you!` too.

### 6. "guards"

> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) §8: the caller must have seen the crime or the murder, or the law must hold a charge against its doer.

A living player inside a guarded area whose speech carries keyword `0x0007` (ClassicUO sends it for "guards") or the word itself calls the guards. Every mobile within 14 tiles of the caller (`GUARD_CALL_RANGE`) is a candidate when it is alive, not a guard, and either a criminal whose guard window is open, or, standing in a guarded area, a murderer or an aggressive creature. The caller can be one: a criminal who shouts "guards" gets its guard. Each candidate's window closes and a guard comes for it, unless a guard that fights it is within reach of it already, or it is hidden: shouting on brings no second guard, and none that finds nobody.

### 7. Guards

A guard is a creature with `Temper::Guard`, brought by logged commands, so a replay sees it come and go:

1. `SpawnCreature` on the candidate's tile: "a guard", body `0x190`, range 0.
2. `GiveWornItem` for full platemail (`0x1415`, `0x1411`, `0x1410`, `0x1414`, `0x1413`, `0x1412`) and a halberd (`0x143E`, two-handed).
3. `Attack` on the candidate.

In the combat planner a guard's swing never misses and its damage is every hit its target has left: one blow kills. A guard fights back when attacked (RFC-0023 §4), and attacking one is a crime. It never chases past `CHASE_RANGE`; a criminal who runs far enough gets away (a guard that teleports after its target is a follow-up).

`guards::Guards` dismisses a guard 10 seconds (`GUARD_LINGER`) after it last had a combatant, with `GameCommand::DespawnCreature { mobile }` (`CommandKind` 201): the creature and all it wears leave the world, with no corpse; it is refused for anything that is not a creature. At boot every guard already in the world gets a full linger. A guard that dies leaves a corpse that decays at once, so its plate is never loot. Spawn rules may not use the guard temper.

## Invariants

> Amended by [RFC-0038](0038-knowledge-gossip-and-names.md) *Built so far*, invariant 1: the law also changes the world through `SetSocialRelation`, to remember a murder (`KnownMurders`), and through `Tell`, by which the townsfolk who saw a crime swear to it (§7).

1. The law changes the world only through `CountMurder`, and guards only through `SpawnCreature`, `GiveWornItem`, `Attack`, `Strike` and `DespawnCreature`, all applied by `apply_command` and replayed by the command replay.
2. The law planner's work each tick is proportional to the criminals, fights, corpses and guard windows it holds, never to the mobiles in the world; it walks the mobiles near a caller only when someone calls the guards.
3. Every notoriety byte and name color a player receives is computed for that player.
4. A creature commits no crime and is counted no murder.

## Alternatives rejected

- **Saving the criminal flag and the attacks.** They last two minutes; saving them would add facts on every swing for state a restart can forgive. The murder count, which lasts, is saved.
- **Keeping one notoriety per mobile in `WarMode`.** It cannot say "gray to you, blue to everyone else", which self-defense needs.
- **Gray for every creature.** Monsters that attack on sight read as harmless; red tells a new player to run, as OSI does.
- **Guards that patrol town.** Hundreds of standing guards would cost planner time all day for a rare event; a guard that appears on call costs nothing until then.

## Follow-ups

- The report-murder gump (`0x7C`-style menu or a server-driven gump) instead of the automatic report, and murder counts that decay with play time.
- NPCs in town who call the guards themselves (ModernUO's fake call by a nearby human), once front 7 brings townsfolk and vendors; ~~vendors that refuse murderers~~ ([RFC-0038](0038-knowledge-gossip-and-names.md) §8).
- Guards for monsters that wander into town without a call, and guards that teleport after a fleeing criminal.
- Beneficial acts (healing a criminal makes you one), stealing, and looting rights on creature corpses (who did the most damage).
- The notoriety of corpses in their name color, and a confirmation before attacking an innocent (the client asks for it only when the server sends the flag).
