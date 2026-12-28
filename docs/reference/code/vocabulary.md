<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# Vocabulary

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

## Request

What a player may ask of the shard, by speech or by a window. In [`crates/uo-world/src/requests.rs`](../../../crates/uo-world/src/requests.rs).

| Name | What it is |
| --- | --- |
| `Show` | To see what the shard keeps of its explorer, or of the Labyrinth. |
| `Cast` | To cast the essence it holds in `slot`, by its power number `active`. |
| `Perform` | To do something with its own body. |
| `Order` | Its pets to obey: all of them in earshot, or the ones `named`. |
| `OpenBank` | A banker to open its bank box. |
| `TellBalance` | A banker to tell the gold in it. |
| `Buy` | A vendor to show its wares. |
| `Sell` | A vendor to make an offer for what it carries. |
| `Accuse` | A guard or a guild officer to hear a charge. |
| `Exchange` | The exchange broker to give gold for its magic stones. |
| `Recover` | The priest to mend its soul. |
| `Remove` | The priest to take out the essence in this slot, or to tell which it could. |
| `Repair` | The blacksmith to mend its gear. |
| `Stable` | The stablemaster to keep a pet. |
| `Claim` | The stablemaster to give back its pets, or the ones `named`. |
| `Rest` | The innkeeper to give it a room. |
| `Tax` | The Crown's collector to tell what it owes, or to take it. |
| `Offer` | The monument to take its offering. |
| `News` | The nearest of the townsfolk to tell a tale. |
| `Help` | Whoever keeps a post to say what it does. |
| `Where` | The nearest of the townsfolk to tell where whoever `line` names is. |

## GameCommand

What may change the world, each logged with its outcome. In [`crates/uo-ecsr/src/command.rs`](../../../crates/uo-ecsr/src/command.rs).

| Name | What it is |
| --- | --- |
| `EnterWorld` | A character enters the world as a new player mobile at the shard's spawn point. |
| `LeaveWorld` | A guest's mobile leaves the world and is despawned with everything it wears, off its mount first (`EcsrWorld::leave_world`). |
| `Move` | A mobile turns to `direction`, or steps that way if it already faces it. |
| `CreateCharacter` | An account creates a player character, offline at the shard's spawn point. |
| `DeleteCharacter` | An account deletes one of its characters, offline, with everything it wears. |
| `LogIn` | A player character comes into the world, where it was when it logged out. |
| `LogOut` | A player character leaves the world and stays saved, offline, where it stood. |
| `SetSkillLock` | A mobile sets which way one of its skills may move ([RFC-0015](../../rfcs/0015-skills.md), [RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `GainSkill` | A mobile's skill gains from use ([RFC-0015](../../rfcs/0015-skills.md) phase 2, [RFC-0046](../../rfcs/0046-original-skills-catalog.md)). The shard rolls whether it gains and how much; `lower` is kept for legacy log replay. The world applies `crate::Skills::gain`. |
| `DecaySkill` | Unused mastery in a mobile's skill softens gently toward `floor` ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `SetStatLock` | The arrow beside a stat in a player's status gump was changed ([RFC-0015](../../rfcs/0015-skills.md) §5). |
| `GainStat` | A mobile's stat gains a point from the use of a skill ([RFC-0015](../../rfcs/0015-skills.md) phase 2). The shard rolls it and whether another stat set to fall gives way; the world applies `crate::Stats::gain`. |
| `SpawnCreature` | The shard spawns a creature it plays by itself ([RFC-0019](../../rfcs/0019-creatures-that-wander.md)). The spawn rule already chose the tile (Z included), so a replay puts it in the same place whatever terrain it has. |
| `SpawnNpc` | The shard spawns a person it plays ([RFC-0026](../../rfcs/0026-people-and-vendors.md)): a creature that wanders around `home` like a calm one, wears `outfit`, and is invulnerable. The spawn rule already chose the tile. |
| `Buy` | A player buys from a vendor ([RFC-0026](../../rfcs/0026-people-and-vendors.md) §4): the units in `paid` leave its gold piles and the stacks in `wares` go into `into`, its backpack, all or nothing. The shard already priced the order, chose the piles and the spots, so a replay neither prices nor looks. |
| `Sell` | A player sells to a vendor ([RFC-0026](../../rfcs/0026-people-and-vendors.md) §6): the units in `sold` leave its stacks and the gold in `paid` goes into `into`, its backpack, all or nothing. The shard already chose what the vendor takes, priced it and picked the spots. |
| `Trade` | Two players complete a secure trade ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md) §1): each side's items go into the other side's backpack, all or nothing. The offers lived in the shard's sessions; only the exchange both accepted is a world change. |
| `Craft` | A player crafts ([RFC-0028](../../rfcs/0028-gathering-and-crafting.md) §3): `used` units leave its piles, and on a success `made` is a new item in a container it carries. On a failure `made` is `None` and `used` is what it lost. The shard rolled the craft and picked the piles and the spot. |
| `Gather` | A player gathers a resource into its backpack ([RFC-0028](../../rfcs/0028-gathering-and-crafting.md) §2): ore it mined or logs it chopped. The shard already checked the tile, the bank and the skill, and picked the stack the units join (or the spot of a new one), so a replay neither looks nor rolls. |
| `DefineItemType` | The shard defines an item type, or redefines it, from its configuration ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)). Every item of the type shares its name, graphic, hue and weight. |
| `SpawnItem` | The shard places an item of a defined type on the ground ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)). The placement rule already chose the tile (Z included), so a replay puts it in the same place. |
| `GiveWornItem` | The shard gives `mobile` a new item to wear at a free `layer`: a backpack for a character made before characters had one. Refused when the layer is taken. |
| `SetWarMode` | A mobile enters or leaves war mode. |
| `Attack` | A mobile picks the mobile it fights, its combatant, or stops fighting with `None` ([RFC-0023](../../rfcs/0023-combat-and-death.md)). |
| `Strike` | A blow that lands: `defender` loses `damage` hits ([RFC-0023](../../rfcs/0023-combat-and-death.md)). The combat planner rolls the damage; the command carries it, so a replay never rolls. |
| `Resurrect` | A ghost comes back to life near an ankh ([RFC-0023](../../rfcs/0023-combat-and-death.md)): its living body returns and its hits are set to a tenth of the maximum. |
| `Teleport` | A mobile is moved at once to `to` on `facet`, as a portal does ([RFC-0024](../../rfcs/0024-a-world-to-walk.md) §5). |
| `Regenerate` | A mobile gets back hits, stamina and mana with time (regeneration, [RFC-0023](../../rfcs/0023-combat-and-death.md) §7). The regeneration planner times the gains; the command carries them, each capped at its pool's max. Refused for a ghost or someone knocked out. |
| `Tire` | A mobile spends stamina: walking while it carries more than it can ([RFC-0025](../../rfcs/0025-gold-stacks-weight-bank.md) §2). The planner works out the loss from the weight; the command carries it, floored at 0. Refused for a ghost. |
| `ConsumeItem` | `mobile` uses up one unit of `item`: a bandage applied, a potion drunk, food eaten (basic parity front 8). A stack loses one; the last unit is despawned. The shard checks that the item is in the mobile's reach before it asks. |
| `DrinkMiasmaAntidote` | `mobile` drinks one unit of the miasma antidote `item`, which keeps the witch's miasma off it until `until_tick` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7 front 15; the shard's rule for how long). The bottle and what it does are one command, so no refusal takes one without the other. An earlier antidote that lasts longer keeps its own tick. The shard checks that the item is an antidote in the mobile's reach before it asks. Refused when `mobile` cannot act (ghost, downed or dead for good) or `item` cannot be used up. |
| `Poison` | `actor` poisons `mobile` at `level` (`0` Lesser to `4` Lethal, basic parity front 12): a poison potion drunk (`actor` is `mobile`), a poisonous bite. Refused for a ghost, for a level past Lethal, and when a poison as strong or stronger is already working (ModernUO `Mobile.ApplyPoison`). |
| `PoisonDamage` | The poison in `mobile` hurts it for `damage` hits (basic parity front 12). The poison planner times and rolls the damage; the command carries it, so a replay never rolls. A dose that leaves no hits kills, or knocks an explorer out as a blow would ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §3). Refused when `mobile` is not poisoned. |
| `CurePoison` | `actor` takes the poison out of `mobile`: a cure potion, a bandage, the poison wearing off by itself (`actor` is `mobile`). The shard rolled whether the cure works. Refused when `mobile` is not poisoned or `actor` is a ghost or knocked out. |
| `EnlistExplorer` | `mobile` becomes an explorer ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6): from now on a lethal blow knocks it out instead of killing it, until its knockout charges run out. The shard enlists the characters that enter Rafdonia. Refused for a ghost, a mobile dead for good, or one already enlisted. |
| `RestoreSoulPower` | `explorer` restores up to `amount` soul power, clamped to its `soul_power_max` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1, §7 front 15). Refused when the mobile is not an explorer, cannot act (ghost, downed or dead for good), or its soul power is already full. |
| `SetResting` | `explorer` begins to rest by an innkeeper, or its rest ends ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.2): it is over or was broken off. A rest is world state, so a restart finds it as it was; how long one takes and where are the shard's rules. Logging out pauses it and logging in goes on with it. To begin is refused for whoever cannot act, is no explorer, holds every knockout charge or is resting already; to end, for whoever is not resting. |
| `KnockoutMobile` | `mobile` falls ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.1): with a knockout charge left it spends one and lies `Downed` until `wake_tick` (the shard's rule: now + `DOWNED_TICKS`); with none it dies for good, `attacker` recorded as its killer. Refused for a ghost, a mobile already down or dead for good, or a `wake_tick` in the past. |
| `ReviveDowned` | `rescuer` gets the downed `mobile` back on its feet, or it wakes by itself (`rescuer` is `mobile`) once its wake tick has come ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.1). Refused when `mobile` is not down or `rescuer` cannot act. |
| `ExecuteDowned` | `attacker` executes the downed `victim` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.1): exactly one knockout charge is drained and nobody may execute the victim again for `EXECUTE_COOLDOWN_TICKS`; a victim with no charge left dies for good. The interruptible cast before it is the shard's. Refused while the victim's cooldown runs, or when it is not down. |
| `RecoverKnockoutCharge` | `mobile` gets one knockout charge back ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.2): a night at an inn (`cost_stones` 0, nothing `paid`) or the temple's fee in magic stones, taken from the `paid` piles it carries. Refused when it holds every charge or cannot act, or when the fee is not `temple_fee` of its earlier temple recoveries or the piles do not add up to it in magic stones. |
| `RecordFirstKill` | `explorer` kills its first `species_prefab` and earns `xp_awarded` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.2). Refused when that first kill is already recorded or no prefab has that name. |
| `CountSpeciesKill` | `explorer` kills one more `species_prefab` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1): the count the drop resonance curve and the bestiary read. Refused when no prefab has that name. |
| `AwardAchievement` | `explorer` accomplishes the achievement `achievement_id` and earns `xp_awarded` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.2). Which achievements exist and whether one was already earned are the shard's rules. |
| `StartLabyrinthCycle` | Opens Labyrinth cycle `cycle_id` now ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2): the Blue portal at `blue_at` and the Red one at `red_at` on `plaza`, both onto the first floor, on the RFC's schedule. Refused while a cycle runs or when `cycle_id` is not after every earlier cycle. |
| `SetPortalState` | Opens or closes `portal`, as the shard does on its ticks ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2). Refused when it is not a portal or already in that state. |
| `StandDescent` | A way down to the second floor stands at `at` on the first floor, for the running cycle ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2): it opens `crate::DESCENT_OPENS_TICKS` into the cycle and closes with the first floor. Refused with no cycle running or when `at` lies off the floor. |
| `StandAscent` | The lower end of a way down stands at `at` on the second floor, for the running cycle ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) §4): it leads back up to the first floor, and opens and closes with the ways down. Refused with no cycle running or when `at` lies off the floor. |
| `EnterPortal` | `mobile` walks through the open `portal` and arrives at `dest_pos` on the floor it leads to; through a plaza portal it enters the running cycle ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2). The arrival spot is the shard's draw, carried so a replay never draws. |
| `ExpelFloor` | The floor on `facet` closes now: every player on it goes to `to_pos` on `to_facet` and leaves the cycle; the first floor's close ends the cycle ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2). Refused before the floor's expulsion tick. |
| `ClearFloor` | The Labyrinth floor on `facet` starts anew ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1): whatever lies loose on it is gone, corpses and terrain marks too, with all they hold. What the shard stood there stays (portals and things of `FIXED_WEIGHT`). Refused for a facet that is no floor. |
| `OpenRift` | The explorer `explorer` offers `cost_stones` magic stones (the units `paid`) at the floor's monument and a rift opens at `at` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1). Refused outside the running cycle or a floor, while a rift stands open, or when `paid` is not exactly the cost. The way out of the last rift goes ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §6). |
| `CloseRift` | The rift `portal` closes: its guardian fell ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1). Refused for anything else. |
| `OpenRiftExit` | The way out of the rift whose guardian fell opens on the floor on `facet` ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §6): a portal at `at`, and at `far_end` its other end, which lets nobody in. Refused outside a running cycle or a floor, and while a rift stands open. |
| `DefineEssence` | Defines essence kind `name`, the prefab its drops share ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1). Refused for a bad name or grade. |
| `DefineMagicStone` | Defines `item_type`, an item type of magic stones of `grade` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1): the stones creatures leave and the temple and the Crown take, counted by the unit. Refused for a bad name or grade. |
| `SpawnEssenceDrop` | Lays an essence of kind `prefab` at `pos` of `facet`, fading at `expires_tick` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.2): what a creature leaves when the drop curve says so. |
| `FadeEssence` | The essence `essence` fades: it lies on the ground and its time is up ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3). Refused before its tick, and for one that is not on the ground: held, carried, in a corpse or absorbed, it does not fade. |
| `AbsorbEssence` | `explorer` absorbs the essence on the ground ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1). Refused when every essence place is taken or its soul power is short. |
| `AdvanceEssenceTaming` | `explorer` tames the essence it holds by `delta` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1). The shard works out the step from the Essence Taming skill; the command carries it. |
| `RemoveEssence` | A temple takes the essence out of `explorer` and destroys it ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §1), for a fee in magic stones taken from the `paid` piles it carries. Refused when it cannot act or does not hold the essence, or when the fee is not `temple_fee` of the essences the temple took from it before or the piles do not add up to it in magic stones. |
| `AssessAnnualTax` | The polity `polity` assesses the explorer `resident` its annual tax of `amount` magic stones, added to what it owes ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §9). The shard counts the residence years. Refused when `polity` is no polity, `resident` no explorer, or `amount` is 0. |
| `PayTax` | `resident` pays `amount` of its tax to `polity` with the magic stone units `paid` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §9). Refused when it owes less, or `paid` is not exactly `amount` stones it carries. |
| `RepairGear` | A blacksmith mends the metal `item` that `mobile` wears or carries ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4): all its integrity comes back for `cost_stones` magic stones, taken from the `paid` piles. Refused when `mobile` cannot act or does not carry it, it is not metal or has lost nothing, or the price is not `repair_fee` of what it lost or the piles do not add up to it. |
| `CastEssenceActive` | `explorer` casts active slot `active_slot` (`0..4`) of absorbed `essence` against optional `target` (self when `None` for utility essences) ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1). |
| `CastInnateActive` | `creature` strikes `target` with the power of its own kind, which is that of an essence of `color` and `grade` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3). It holds no essence, pays no soul power and never drifts. |
| `ChargeFragmentStone` | The shard makes `item` a fragment stone holding `charges` readings that each reach `lookback_ticks` back ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1): a new stone, or one recharged. Refused for anything that is not an item. |
| `InspectFragmentStone` | `mobile` reads the past with the fragment stone `stone` it carries, from `target_tick` to the tick of the reading, within `radius` tiles of where it stands ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.2): one charge is spent. The shard reads what the stone shows from the op-log; it changes nothing in the world. Refused when the stone is spent or `target_tick` lies beyond its reach back. |
| `Restore` | `patient` gets back hits, stamina and mana from something `actor` did: a bandage applied, a potion drunk (basic parity front 8). The shard rolled the amounts; the command carries them, each capped at its pool's max, so a replay never rolls. Refused when either is a ghost or knocked out. |
| `Eat` | `mobile` eats one unit of `item` (basic parity front 8): it is `fill` less hungry, up to full, and gets `stam` stamina back. The shard knows how filling the food is and rolled the stamina; refused for a ghost, someone knocked out or a mobile already full. |
| `GrowHungry` | `mobile` grows one step hungrier with time (ModernUO's food decay, basic parity front 8). Refused once it is starving. |
| `Hide` | `mobile` hides itself from sight (the Hiding skill, basic parity front 8), able to take `stealth_steps` steps before it shows itself. The shard rolled the skill; this also leaves war mode. Refused for a ghost. |
| `Reveal` | `mobile` shows itself again: it moved, fought or used something. Refused when it was not hidden. |
| `DecayCorpse` | A corpse decays: it and everything in it are despawned ([RFC-0023](../../rfcs/0023-combat-and-death.md)). So does a fixture the shard laid and takes back, a thing of `FIXED_WEIGHT`: an ore vein whose cycle is over ([RFC-0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md)). |
| `SpawnItemIn` | The shard puts a new item of a defined type into a container: loot in a creature's corpse ([RFC-0023](../../rfcs/0023-combat-and-death.md) §8). The loot roll already chose the amount and the spot in the gump, so a replay puts the same item in the same place without rolling. |
| `CountMurder` | A mobile's murder count goes up by one ([RFC-0027](../../rfcs/0027-notoriety-and-guards.md)): `victim` died while `murderer`'s criminal aggression on it was fresh, and the victim reports it. The law planner decides who counts; the command carries the result, so a replay never re-decides. |
| `DespawnCreature` | A creature leaves the world for good, with everything it wears ([RFC-0027](../../rfcs/0027-notoriety-and-guards.md)): a guard dismissed after its work, so it leaves no corpse. |
| `Tame` | `tamer` becomes the master of `creature` ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §2): Animal Taming succeeded, so the creature drops its fight and follows its new master. The shard rolled the skill; the command carries the result. |
| `OrderPet` | `master` gives its pet `pet` a standing order by speech ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §3). An `Attack` order also makes the target the pet's combatant, and `Stop` ends its fight. Refused when `pet` is not `master`'s. |
| `ReleasePet` | `master` releases its pet `pet`, which turns wild ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §3). Refused when `pet` is not `master`'s. |
| `Mount` | `rider` mounts its pet `mount` ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §4) and wears the mount item. Refused unless `mount` is a living, rideable pet of the living `rider` and neither already rides. |
| `Dismount` | `rider` gets off its mount, which stands on the rider's tile ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §4). |
| `StablePet` | `keeper`, a stablemaster, takes in the pet `pet` of `master` ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §5) for `cost_stones` magic stones, taken from the `paid` piles. Refused unless `pet` is a living pet of `master` that is out, unloaded and not fighting, and the piles add up to the price. |
| `ClaimPet` | `master` takes its pet `pet` out of the stable ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §5): it stands by its master and follows. |
| `RenamePet` | `master` gives its pet `pet` a name ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §6). Refused unless `name` is a pet's name. |
| `SpawnMirrorSpirit` | Spawns a Mirror Spirit entity at congruent coordinates `at` in `mirror_facet` ([RFC-0006](../../rfcs/0006-design-pillars.md) B4). |
| `EntangleEntities` | Adds a symmetric `EntangledWith` pair between two entities (refusing self-entanglement). |
| `SeverEntanglement` | Removes a symmetric `EntangledWith` pair between two entities. |
| `PerturbMirror` | Propagates a material perturbation across `EntangledWith` mirror spirits. |
| `StepMirrorPhase` | Steps deterministic resonance decay and phase updates across all mirror spirits. |
| `ApplyStimulus` | Applies a physical stimulus to a tile/radius or target entity (`CommandKind` 140). |
| `StepChemistryTick` | Advances deterministic material chemistry by one simulation tick (`CommandKind` 141). |
| `PlaceTerrainMark` | Places or strengthens a forensic ground mark on a tile (`CommandKind` 142). |
| `DefineMaterialPrefab` | Defines or redefines a material prefab with inheritable `MaterialProps` (`CommandKind` 143). |
| `SpawnCollective` | Spawns a first-class flat-ontology collective entity (guild, village, cult, market, polity). |
| `SpawnCrisis` | Spawns a first-class crisis entity (invasion, miasma, plague, succession war). |
| `SetSocialRelation` | Sets or updates a social/economic relationship edge between two serialised entities. |
| `RemoveSocialRelation` | Removes a social/economic relationship edge between two serialised entities. |
| `SetCrisisStage` | Transitions a crisis entity's lifecycle stage and optional intensity. |
| `RecomputeCollectiveAggregates` | Recomputes cached aggregates (`cohesion`, `wealth`, `reputation`, `threat`, `morale`, `member_count`) on a collective entity from the live relation graph. |
| `AssignMind` | Assigns or initializes a `Mind` component on an entity (`CommandKind = 150`). |
| `SetMindTier` | Promotes or demotes an entity's `MindTier` with an auditable reason and diegetic signifier (`CommandKind = 151`). |
| `MindAct` | Executes a mind-chosen action grounded at `based_on_tick` with its full `CausalRecord` (`CommandKind = 152`). |
| `RecordChronicle` | Materializes a physical readable UO chronicle item (`chronicle_book`) in the world (`CommandKind = 153`). |
| `SetRuleKey` | The shard's rules know `entity` by `key` from now on (`CommandKind = 370`, [RFC-0053](../../rfcs/0053-a-name-is-only-text.md)): a collective the shard just made, or whoever a save from before the keys holds. |
| `SetBodyScale` | Sets a mobile's `BodyScale` percentage, clamped to `50..=250` (`CommandKind = 350`, [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1). |
| `SetNarrowPassages` | The narrow passages of `facet` are `passages` from now on, and no others (`CommandKind = 352`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §2, [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1): a giant fits none. |
| `RaiseBarrier` | Lays pieces of an item type on tiles, and nobody passes over them or sees past them until they break (`CommandKind = 353`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `HangDoors` | The doors of `facet` are `doors` from now on, and no others (`CommandKind = 355`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). One that hangs already stays as it is, open or shut and however worn; a new one is shut. |
| `SetDoor` | A door opens or shuts (`CommandKind = 356`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `ClearAway` | An item that lies in the open is gone (`CommandKind = 357`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): the shard put it there and takes it away. |
| `SetFloorPlan` | `facet` is planned like this from now on, in place of the plan it had (`CommandKind = 354`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1): which chambers it has, and what joins them. |
| `RaiseStructure` | Raises a building of rooms with its origin at the north-west corner of a tile (`CommandKind = 380`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). Yields the building. |
| `SetWallPortal` | A door or a window of a building is opened, shut, locked or barred (`CommandKind = 381`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `StrikeWall` | A wall of a building takes `damage`; one with nothing left is broken through (`CommandKind = 382`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). Yields the breach, if it made one. |
| `SettleAir` | The rooms whose walls were broken through are found to be open to the weather, or not (`CommandKind = 383`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `RepairWall` | A damaged or breached wall of a building is repaired by `amount` (`CommandKind = 384`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). Restoring a breached wall to full hit points seals its breaches and marks adjacent rooms for `Self::SettleAir`. |
| `DemolishStructure` | Demolishes a building of rooms and every cell, wall and portal belonging to it (`CommandKind = 385`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `InjectCellAtmosphere` | Adds smoke and/or heat to a building's `SpaceCell` (`CommandKind = 386`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `StepStructureAtmosphere` | Advances smoke diffusion, thermal conduction, cooling and flammable wall ignition across every building with an active `CellAtmosphere` (`CommandKind = 387`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `ApplyAtmosphereHazard` | Applies deterministic environmental smoke/heat damage to `mobile`'s `Vitals` (`CommandKind = 388`, [RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `Tell` | `teller` says something of somebody to `hearers`, and stands by it as `stance` (`CommandKind = 360`, [RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7). With no hearers it gives its word and has told nobody yet, as a witness does. Yields the tale. |
| `PerformAction` | Performs a universal physical verb (`Throw`, `Shove`, `Scrutinize`) (`CommandKind = 351`, [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3). |
| `LiftItem` | A mobile lifts an item onto its cursor (`0x07`). |
| `DropItem` | A mobile drops its currently held item on the ground or into a container (`0x08`). |
| `ReturnHeldItem` | The item on `mobile`'s cursor goes back where it was lifted from (a refused drop), or to the mobile's feet if that place is gone. |
| `EquipItem` | A mobile equips an item onto `wearer` at `layer`. |
| `IssueDocument` | An authority issues a physical written claim document, unsealed until `Self::SealDocument`. |
| `SealDocument` | An authority strikes an authentic `AuthoritySeal` onto a document. |
| `ForgeDocument` | A forger fabricates a counterfeit physical claim document with a forged seal. |
| `BreakSeal` | An actor breaks the wax/authority seal on a physical document. |
| `DestroyDocument` | An actor destroys a physical document item, despawning it and severing `BackedBy` links. |
| `VerifyClaim` | A verifier audits a physical document against `scrutiny_skill` (causal op-log record). |

## Fact

What a command changed, in the op-log. In [`crates/uo-ecsr/src/fact.rs`](../../../crates/uo-ecsr/src/fact.rs).

| Name | What it is |
| --- | --- |
| `Spawn` | A new serialised entity, with its marker tag and optional `IsA` prefab. |
| `SpawnSocial` | A new non-wire social entity (collective or crisis) with its optional `IsA` prefab. |
| `Despawn` | An entity left the world (pairs pointing at it are cleaned up by Flecs as on the live world). |
| `SetComponent` | A component set to a new value on an entity (an instance-owned override). |
| `RemoveComponent` | An instance-owned component removed from an entity. |
| `AddRelation` | A relationship pair added (exclusive relations replace their previous target, and symmetric ones gain their mirror edge, exactly as on the live world). |
| `RemoveRelation` | A relationship pair removed. |
| `DefineFaction` | A named faction or guild created. |
| `DefinePrefab` | A named prefab (an item type, [RFC-0021](../../rfcs/0021-items-on-the-ground.md)) created or redefined with exactly these components: ones it had and the list leaves out are removed. Instances see the change for every component they share rather than own. |
| `ReserveSerial` | A serial handed out to an entity whose own facts the log leaves out (a player mobile that lives only as long as its session). No world method records it: the shard writes it in place of that entity's `Spawn`, so a world rebuilt from facts never hands the serial out again. |

## SnapshotComponent

What an entity may be made of, in a save. In [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs).

| Name | What it is |
| --- | --- |
| `Name` | Display name. |
| `RuleKey` | What the shard's rules know it by ([RFC-0053](../../rfcs/0053-a-name-is-only-text.md)). |
| `Position` | 3D tile position. |
| `Facing` | Facing direction and running state. |
| `Body` | Art/body graphic. |
| `Hue` | Color hue. |
| `EquipSlot` | Equipment layer (alongside an `EquippedBy` relation). |
| `Weight` | Weight in stones. |
| `Stats` | Strength, dexterity, and intelligence. |
| `Vitals` | Hit, stamina, and mana pools. |
| `WarMode` | War mode state and notoriety. |
| `LiftOrigin` | Pre-lift placement of a currently held item. |
| `PlayerCharacter` | The account that plays this mobile. |
| `Skills` | Skill values and locks. |
| `Creature` | Home and range of a creature the shard plays ([RFC-0019](../../rfcs/0019-creatures-that-wander.md)). |
| `Amount` | Units in a stack of an item ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)). |
| `Collective` | First-class flat-ontology collective entity and its cached aggregates. |
| `Crisis` | First-class crisis entity. |
| `Mind` | Tiered cognitive agency component ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md)). |
| `ChronicleEntry` | Physical readable chronicle entry on a book/scroll item ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §7). |
| `ClaimRecord` | Physical written claim on a document item ([RFC-0006](../../rfcs/0006-design-pillars.md) B2). |
| `AuthoritySeal` | Physical wax or stamped seal on a document item ([RFC-0006](../../rfcs/0006-design-pillars.md) B2). |
| `MaterialProps` | Orthogonal material properties ([RFC-0006](../../rfcs/0006-design-pillars.md) Pillar B1). |
| `MaterialState` | Per-instance dynamic material state ([RFC-0006](../../rfcs/0006-design-pillars.md) Pillar B1). |
| `TerrainMark` | Local forensic terrain mark ([RFC-0009](../../rfcs/0009-terrain-cells-biomes.md)). |
| `MirrorSpirit` | Cross-realm mirror spirit state ([RFC-0006](../../rfcs/0006-design-pillars.md) pillar B4). |
| `Dead` | A ghost's living body and hue ([RFC-0023](../../rfcs/0023-combat-and-death.md)). |
| `Murders` | Murders a mobile was reported for ([RFC-0027](../../rfcs/0027-notoriety-and-guards.md)). |
| `Hunger` | How fed a mobile is (basic parity front 8). |
| `PetOrder` | The standing order of a pet ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| `WildName` | What a renamed pet was called in the wild ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| `StatLocks` | The lock arrows of a mobile's stats ([RFC-0015](../../rfcs/0015-skills.md) §5). |
| `Hidden` | A mobile hidden from sight (basic parity front 8). |
| `Poisoned` | A poisoned mobile (basic parity front 12). |
| `MiasmaProtection` | A mobile the miasma does not dim ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7). |
| `Barrier` | An item that stands in the way ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `Door` | The leaf of a door ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `ExplorerProgress` | An explorer's progression and knockout charges ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1). |
| `Downed` | A knocked-out mobile ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6). |
| `Permadead` | A mobile dead for good ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6). |
| `Epitaph` | What is left of an account's explorer dead for good ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.3). |
| `ExecuteCooldown` | A downed victim that cannot be executed yet ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6). |
| `InnRest` | A rest being taken at an inn ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.2). |
| `LabyrinthCycle` | A cycle of the Labyrinth ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2). |
| `PortalGate` | A portal to the Labyrinth ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2). |
| `FloorRule` | The rule of a Labyrinth floor ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2). |
| `CycleEntry` | How an explorer entered the Labyrinth this cycle ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2). |
| `EssenceProps` | What an essence grants ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3). |
| `EssenceDrop` | An essence lying on the ground ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3). |
| `MagicStone` | A magic stone ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3). |
| `FragmentStone` | A fragment stone that reads the past ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3). |
| `BodyScale` | Per-mobile scale percentage (`50..=250`, [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1). |
| `NarrowPassage` | Narrow-passage region blocking giant mobiles ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md), [RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1). |
| `Space` | A chamber of a floor ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `Opening` | What joins a floor's chambers ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `Tale` | Something people say ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7). |
| `StructureRoot` | A building ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `BlueprintKey` | What a part of a building is in its blueprint ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `SpaceCell` | A room of a building ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `BoundarySegment` | A wall of a building ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `WallPortal` | A way through a wall ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `AirtightDirty` | A room whose walls changed ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `CellAtmosphere` | Live smoke and heat inside a room ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `VerticalLink` | A vertical stairwell link between storeys ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |

## RelationKind

How two entities may be tied. In [`crates/uo-ecsr/src/snapshot.rs`](../../../crates/uo-ecsr/src/snapshot.rs).

| Name | What it is |
| --- | --- |
| `InFacet` | `(InFacet, Facet)` spatial placement. |
| `ContainedIn` | `(ContainedIn, Container)` acyclic containment. |
| `EquippedBy` | `(EquippedBy, Mobile)` equipment slot. |
| `HostileTo` | Symmetric combat hostility. |
| `AlliedWith` | Symmetric alliance. |
| `MemberOf` | Non-exclusive faction membership. |
| `HeldBy` | `(HeldBy, Mobile)` item currently lifted by a mobile. |
| `Targeting` | `(Targeting, Target)` aim. |
| `Knows` | `DontFragment` acquaintance tag relation `(Knows, Target)`. |
| `Opinion` | `DontFragment` signed opinion relation `(Opinion, Target)` with `RelationData::Opinion`. |
| `Owes` | `DontFragment` debt relation `(Owes, Creditor)` with `RelationData::Owes`. |
| `TradesWith` | `DontFragment` commercial tie tag relation `(TradesWith, Partner)`. |
| `CollectiveMember` | `DontFragment` collective membership `(CollectiveMember, Collective)` with `RelationData::CollectiveMember`. |
| `BackedBy` | `(Entity, BackedBy, DocumentItem)` physical evidentiary backing. |
| `IssuedBy` | `(DocumentItem, IssuedBy, AuthorityEntity)` physical authorship/issuance. |
| `EntangledWith` | Symmetric cross-realm entanglement `(EntityA, EntangledWith, EntityB)`. |
| `ControlledBy` | `(Pet, ControlledBy, Master)` a tamed creature's owner ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| `RiddenBy` | `(Mount, RiddenBy, Rider)` a mount and who rides it ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| `StabledBy` | `(Pet, StabledBy, Keeper)` a pet in a stable and who keeps it ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)). |
| `GrappledBy` | `(Held, GrappledBy, Grappler)` a mobile and who holds it ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md)). |
| `FirstKill` | `DontFragment` tag relation `(Explorer, FirstKill, SpeciesPrefab)` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)). |
| `SpeciesKills` | `DontFragment` relation `(Explorer, SpeciesKills, SpeciesPrefab)` with `RelationData::SpeciesKills` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)). |
| `AbsorbedEssence` | `DontFragment` relation `(Explorer, AbsorbedEssence, Essence)` with `RelationData::AbsorbedEssence` ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md)). |
| `KnownMurders` | `DontFragment` relation `(Knower, KnownMurders, Murderer)` with `RelationData::KnownMurders` ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md)). |
| `ConnectedVia` | `(Space, ConnectedVia, Opening)` a chamber and a way out of it ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1). |
| `About` | `DontFragment` tag relation `(Tale, About, Whom)`: who is said to have done it ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md)). |
| `Against` | `DontFragment` tag relation `(Tale, Against, Victim)`: to whom ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md)). |
| `Holds` | `DontFragment` relation `(Listener, Holds, Tale)` with `RelationData::Holds` ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md)). |
| `PartOfStructure` | `(cell \| wall \| portal, PartOfStructure, building)` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `BoundedBy` | `DontFragment` tag relation `(cell, BoundedBy, wall)` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `HostedIn` | `DontFragment` tag relation `(portal, HostedIn, wall)` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `Connects` | `DontFragment` tag relation `(portal, Connects, cell)` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
| `Supports` | `DontFragment` tag relation `(lower_wall, Supports, upper_wall)` ([RFC-0065](../../rfcs/0065-parametric-bim-lite-buildings.md) §4). |
