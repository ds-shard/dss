<!-- Written by `cargo xtask docs` from the source code. Do not edit by hand. -->

# uo-world

Written from the comments and constants of the code, which own what is said here. To change a line, change it there and run `cargo xtask docs`.

Deterministic Ultima Online shard loop bridging `uo-net` events/commands and `uo-ecsr`.

## Files

| File | What it is |
| --- | --- |
| [`accounts.rs`](../../../crates/uo-world/src/accounts.rs) | Login accounts ([RFC-0012](../../rfcs/0012-accounts-and-characters.md)): password hashes and the checks that run off the tick loop. |
| [`alchemy.rs`](../../../crates/uo-world/src/alchemy.rs) | Miasma alchemy ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7 front 15): how the draughts are brewed, deterministic `SoulPower` restoration clamping, and tick-bounded miasma protection for players in Rafdonia's grey perimeter. |
| [`alloys.rs`](../../../crates/uo-world/src/alloys.rs) | Steel ([RFC-0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md) §7): an alloy a smelter makes, never an ore. No vein, rock or body has any. |
| [`appearance.rs`](../../../crates/uo-world/src/appearance.rs) | What a new character looks like ([RFC-0013](../../rfcs/0013-character-creation.md)). |
| [`armor.rs`](../../../crates/uo-world/src/armor.rs) | Armor ([RFC-0023](../../rfcs/0023-combat-and-death.md) §7): how much of a blow the pieces a mobile wears take away. |
| [`atlas.rs`](../../../crates/uo-world/src/atlas.rs) | The atlas: the shard's land as pictures and one page that shows them, with every shop, public building, square and chamber on it ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §5). |
| [`bank.rs`](../../../crates/uo-world/src/bank.rs) | Bank boxes ([RFC-0025](../../rfcs/0025-gold-stacks-weight-bank.md) §3): a container a player wears on the bank layer, which it can reach only while a banker it spoke to is near. |
| [`bearings.rs`](../../../crates/uo-world/src/bearings.rs) | What the people of the city know of its plan ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): which room somebody stands in, where the nearest bakery is, and whose bedroom a stranger just walked into. |
| [`bestiary.rs`](../../../crates/uo-world/src/bestiary.rs) | What a player asks the shard about its explorer ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1, §6.3), by typing a word after a `[`: `[progresso`, `[bestiario`, `[epitafios`, `[boatos` (`hearsay.rs`) and `[labirinto` (`guide.rs`). Only the one who asks sees the question and the answer: a window on a client that draws them (`windows.rs`, `sheets.rs`), system messages on any other, or when there is nothing to show. |
| [`blacksmithy.rs`](../../../crates/uo-world/src/blacksmithy.rs) | Blacksmithy (basic parity front 15, [RFC-0028](../../rfcs/0028-gathering-and-crafting.md) §5): the smith's tools, the anvil and the forge it must stand by, and what it makes of iron ingots. |
| [`blast.rs`](../../../crates/uo-world/src/blast.rs) | Unified blast damage ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §7, Emenda 1 §2): an explosion strikes every intact wall within range using pure integer linear attenuation, and says which walls that bore others it broke. What comes of that is for whoever hears it (`events.rs`). |
| [`bodies.rs`](../../../crates/uo-world/src/bodies.rs) | What a body looks and sounds like in a fight ([RFC-0023](../../rfcs/0023-combat-and-death.md) §5): which animation group it uses, which action plays a swing or a blow taken, and its sounds. |
| [`body_scale.rs`](../../../crates/uo-world/src/body_scale.rs) | How big a body is, who is told, and how far it reaches ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §1). |
| [`boot.rs`](../../../crates/uo-world/src/boot.rs) | Booting a shard: client data, the database, the world it loads, and the handle that stops it. |
| [`breaches.rs`](../../../crates/uo-world/src/breaches.rs) | Holes in the walls of the city's buildings ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): a tool brings a wall down tile by tile, and masons put it up again. |
| [`catalog.rs`](../../../crates/uo-world/src/catalog.rs) | The Labyrinth's catalog of its first two floors ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3, §7 front 5): essences, creatures, monster parts and artifacts, written in `data/labyrinth/floors_1_2.toml` and embedded when the crate is built. That file owns these numbers; the code only says where the creatures live and when they rise (`crate::floor1`, `crate::floor2`, `crate::rift`). |
| [`cavern.rs`](../../../crates/uo-world/src/cavern.rs) | Where things stand on the Labyrinth's first floor ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) §3), read from the plan of the Crystal Cavern: the nests of each species, the great nests its guardian picks one of, where explorers arrive, and the chambers veins lie in. |
| [`chemistry.rs`](../../../crates/uo-world/src/chemistry.rs) | What chemistry does to the screens ([RFC-0006](../../rfcs/0006-design-pillars.md) B1). |
| [`chronicler.rs`](../../../crates/uo-world/src/chronicler.rs) | Read-only WAL sidecar Chronicler (`RFC-0018` §7). |
| [`city_fire.rs`](../../../crates/uo-world/src/city_fire.rs) | Fire in the houses of the city ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §7). |
| [`collapse.rs`](../../../crates/uo-world/src/collapse.rs) | Top-down structural collapse ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §7, Emenda 1 §2). |
| [`combat.rs`](../../../crates/uo-world/src/combat.rs) | Combat ([RFC-0023](../../rfcs/0023-combat-and-death.md)): mobiles that swing at their combatant with what they wield, creatures that fight back and chase. |
| [`command.rs`](../../../crates/uo-world/src/command.rs) | Applying `GameCommand`s to the world ([RFC-0008](../../rfcs/0008-op-log-ledger.md) §2–3). |
| [`command/combat.rs`](../../../crates/uo-world/src/command/combat.rs) | What the commands of fighting do to the world: blows, poison, knockouts and executions. |
| [`command/creature.rs`](../../../crates/uo-world/src/command/creature.rs) | What the commands on creatures do to the world: who comes and goes, and pets, mounts and stables. |
| [`command/economy.rs`](../../../crates/uo-world/src/command/economy.rs) | What the commands of the economy do to the world: vendors, crafts, trades, taxes, repairs. |
| [`command/labyrinth.rs`](../../../crates/uo-world/src/command/labyrinth.rs) | What the commands of the Labyrinth do to the world: cycles, floors, gates and rifts. |
| [`command/litter.rs`](../../../crates/uo-world/src/command/litter.rs) | What the commands on what players leave on the ground do to the world. |
| [`config.rs`](../../../crates/uo-world/src/config.rs) | The shard's configuration: every knob `uo-server` reads from its TOML. |
| [`containers.rs`](../../../crates/uo-world/src/containers.rs) | Containers a client can open: which gump each container graphic shows, and where in that gump an item may lie. |
| [`content.rs`](../../../crates/uo-world/src/content.rs) | Validated world content carried as a value instead of read from globals ([RFC-0055](../../rfcs/0055-world-data-out-of-the-binary.md) step 1). |
| [`context_menu.rs`](../../../crates/uo-world/src/context_menu.rs) | Context menus (`0xBF` `0x13` to `0x15`, [RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §3): what a player can do with what it points at, and doing it. |
| [`crafting.rs`](../../../crates/uo-world/src/crafting.rs) | Crafting (basic parity front 15, [RFC-0028](../../rfcs/0028-gathering-and-crafting.md) §3, §5, §6): carpentry from logs, blacksmithy from ingots and Rafdonia's alchemy, with the classic craft menu. |
| [`creature_casts.rs`](../../../crates/uo-world/src/creature_casts.rs) | Creatures that cast ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3): in a fight, a kind of the Labyrinth strikes now and then with the power of the essence it leaves. |
| [`creature_file.rs`](../../../crates/uo-world/src/creature_file.rs) | The `[[creatures]]` table of a TOML file ([RFC-0019](../../rfcs/0019-creatures-that-wander.md)): one spawn rule, as the shard's configuration (`uo-server.example.toml`) and the Labyrinth's catalog (`data/labyrinth/floors_1_2.toml`, `crate::catalog`) both write it, and what makes it a `CreatureSpawn`. One parser, so the two read every field the same way. |
| [`creatures.rs`](../../../crates/uo-world/src/creatures.rs) | Creatures the shard plays by itself ([RFC-0019](../../rfcs/0019-creatures-that-wander.md)): spawn rules that keep their numbers up, and wandering that walks each creature around its home with the A\* of `uo-data`. |
| [`death.rs`](../../../crates/uo-world/src/death.rs) | Death ([RFC-0023](../../rfcs/0023-combat-and-death.md) §6): falling, corpses and what they hold, announcing deaths, and ghosts brought back to life. |
| [`doors.rs`](../../../crates/uo-world/src/doors.rs) | The doors of the city's buildings ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1): where the plan hangs them, who opens them, and how they shut by themselves. |
| [`drag_drop.rs`](../../../crates/uo-world/src/drag_drop.rs) | Dragging and dropping ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)): lifting items, dropping them on the ground, in containers or on stacks, and wearing them. |
| [`equivalence.rs`](../../../crates/uo-world/src/equivalence.rs) | [RFC-0008](../../rfcs/0008-op-log-ledger.md) end to end: a long random game, played through the shard's own entry points, ends in the same world whichever way the world is rebuilt. |
| [`essences.rs`](../../../crates/uo-world/src/essences.rs) | Essence combat loop ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3, §7 front 9): a drop fading on the ground or absorbed with a double click, speech/macro activation, brief wind-up interruptible by `Shove`/damage, cooldowns, wire visual effects (`0x70`/`0xC0`), and `0x11` status sync after `SoulPower` expenditure. |
| [`events.rs`](../../../crates/uo-world/src/events.rs) | What one subsystem does that others answer to: the queue of domain events, and the ordered list of the subsystems that hear them. |
| [`exchange.rs`](../../../crates/uo-world/src/exchange.rs) | Rafdonia's Exchange House NPC ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1, §7 front 6): converts `MagicStone` stacks in a speaker's backpack into gold coins through logged `EconomyCmd::Sell` commands. |
| [`fauna.rs`](../../../crates/uo-world/src/fauna.rs) | The tamable fauna of Rafdonia's wild ring ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1, Phase 2): herds of horses, llamas and forest ostards to tame and ride ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md)), and pack horses and pack llamas, beasts of burden for the stones and the loot an explorer brings back. |
| [`feats.rs`](../../../crates/uo-world/src/feats.rs) | Experience ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1): the first kill of each species and feats. A level gives a place for one more essence and more soul power (`uo_ecsr::xp_for_level`). |
| [`field_of_view.rs`](../../../crates/uo-world/src/field_of_view.rs) | Whom a player sees by where it looks and by what stands between ([RFC-0066](../../rfcs/0066-field-of-view.md)). |
| [`fight_numbers.rs`](../../../crates/uo-world/src/fight_numbers.rs) | The numbers of how creatures fight ([RFC-0051](../../rfcs/0051-threat-and-how-creatures-fight.md)), all in this one file. |
| [`filling.rs`](../../../crates/uo-world/src/filling.rs) | Views being filled ([RFC-0021](../../rfcs/0021-items-on-the-ground.md) §5). What lies on the ground around a player goes to its client at most `ITEMS_PER_TICK` items a tick, nearest first: `uo-net` cuts a client with more packets waiting than its queue holds, and nothing limits how many items lie in one place. Never saved or logged. |
| [`fire_sight.rs`](../../../crates/uo-world/src/fire_sight.rs) | What a player sees of a fire ([RFC-0067](../../rfcs/0067-one-language-for-places.md), amendment 7): a flame on each tile where something burns, and smoke at the open doorways and the holes of a house whose air is bad. |
| [`floor1.rs`](../../../crates/uo-world/src/floor1.rs) | The Labyrinth's first floor ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2–3, §7): its creatures, the essence kind each leaves, the magic stones in their corpses, and the resonance drop curve `P(n) = p0 × (1 + n / K)`. |
| [`floor2.rs`](../../../crates/uo-world/src/floor2.rs) | The Labyrinth's second floor ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2): the first floor's ways down, the floor's creatures, and its own expulsion three hours into the cycle, an hour after the first floor's. Its land and its places are in `wilds.rs` ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) §2). |
| [`food.rs`](../../../crates/uo-world/src/food.rs) | Food and potions (basic parity front 8): what each one does, decided without the world. |
| [`footwork.rs`](../../../crates/uo-world/src/footwork.rs) | How a creature moves in a fight ([RFC-0051](../../rfcs/0051-threat-and-how-creatures-fight.md) §5): after its foe, around what stands between them, beside the others that are on it already, and away when it loses its nerve. |
| [`fragment.rs`](../../../crates/uo-world/src/fragment.rs) | The fragment stone that reads the past ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.2, Phase 2 forensics). |
| [`fragment/past.rs`](../../../crates/uo-world/src/fragment/past.rs) | What a fragment stone finds in the op-log: the acts near one spot, in one pass over the commands and facts of the stretch it reaches back to. Nothing here touches the live world, so it runs off the shard loop. |
| [`gains.rs`](../../../crates/uo-world/src/gains.rs) | Skills and stats that rise with use, plus mastery decay above the floor ([RFC-0015](../../rfcs/0015-skills.md), [RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| [`gossip.rs`](../../../crates/uo-world/src/gossip.rs) | Gossip ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7): what the townsfolk saw, they tell, and whoever hears it holds it. |
| [`grapple.rs`](../../../crates/uo-world/src/grapple.rs) | `Grapple` on the shard ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3): what a hold costs as it goes on, and what everyone sees of it. |
| [`guards.rs`](../../../crates/uo-world/src/guards.rs) | Town guards ([RFC-0027](../../rfcs/0027-notoriety-and-guards.md)): called by a "guards" shout in a guarded area, they appear on the criminal, kill it with one blow and leave once they have no one to fight. |
| [`guide.rs`](../../../crates/uo-world/src/guide.rs) | What tells an explorer where the Labyrinth stands and what the plaza is for ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2), so nobody waits by a shut portal without knowing for what. |
| [`harvest.rs`](../../../crates/uo-world/src/harvest.rs) | Gathering (basic parity front 15, [RFC-0028](../../rfcs/0028-gathering-and-crafting.md) §1–2): mining ore and chopping logs. |
| [`headless.rs`](../../../crates/uo-world/src/headless.rs) | A shard without sockets, for tests, replays and tools that drive it tick by tick. |
| [`healing.rs`](../../../crates/uo-world/src/healing.rs) | Bandages (basic parity front 8): applying them takes time, and the healer's skills decide how much they heal. |
| [`hearsay.rs`](../../../crates/uo-world/src/hearsay.rs) | The tales a player was told, as `[tales` shows them ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7): on whose word each stands and who denies it. Whether it is true the shard does not say, here or anywhere: that is the player's to make of it. |
| [`hiding.rs`](../../../crates/uo-world/src/hiding.rs) | Skills used by asking for them (`0x12` type `0x24`, or `UseSkill` of `0xBF 0x4E57`) and the Hiding skill (basic parity front 8). |
| [`history.rs`](../../../crates/uo-world/src/history.rs) | The world as it was at a past tick ([RFC-0008](../../rfcs/0008-op-log-ledger.md) phase 4). |
| [`hurry.rs`](../../../crates/uo-world/src/hurry.rs) | A test aid: the Labyrinth in a hurry (`crate::ShardConfig::labyrinth_hurry`), for a load run or a tester that cannot wait two hours for a cycle to go round ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2). |
| [`inn_temple.rs`](../../../crates/uo-world/src/inn_temple.rs) | Getting knockout charges back in Rafdonia ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.2): a free rest at an inn, or the temple's fee in magic stones. Both end in a logged `RecoverKnockoutCharge`; a rest being taken is world state (`uo_ecsr`'s `InnRest`), so neither a restart nor a lost connection takes away what was rested: only the explorer who walks off or falls loses it. The temple also takes an absorbed essence out, and destroys it, for a fee of its own ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §1, a logged `RemoveEssence`). |
| [`interactions.rs`](../../../crates/uo-world/src/interactions.rs) | What a player's double click and a step or look ahead set off: the ordered handlers a subsystem registers with, so that `uses.rs` and `doors.rs` name none of the others. |
| [`item_file.rs`](../../../crates/uo-world/src/item_file.rs) | The `[[item_types]]` table of a TOML file ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)), as the shard's configuration (`uo-server.example.toml`) and the plaza's file (`data/rafdonia/plaza.toml`, `crate::plaza_file`) both write it, and what makes it an `ItemType`. |
| [`items.rs`](../../../crates/uo-world/src/items.rs) | Items lying on the ground ([RFC-0021](../../rfcs/0021-items-on-the-ground.md)): item types the shard defines from its configuration, and placement rules that keep an item of a type on a tile. |
| [`knockout.rs`](../../../crates/uo-world/src/knockout.rs) | Explorers fall instead of dying ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6): who is enlisted, what the players see when one is knocked out or falls for good, and the five-second execution a player casts over a downed explorer. The rules themselves are the executors' (`command.rs`), so a replay applies them from the log; the casts are planner state, never saved. |
| [`law.rs`](../../../crates/uo-world/src/law.rs) | Notoriety, crimes, murders and guards ([RFC-0027](../../rfcs/0027-notoriety-and-guards.md)). |
| [`ledger.rs`](../../../crates/uo-world/src/ledger.rs) | Domain port for what somebody has to pay with and what it owes: the gold and the magic stones it carries or banked, and its debts. |
| [`lib.rs`](../../../crates/uo-world/src/lib.rs) | Deterministic Ultima Online shard loop bridging `uo-net` events/commands and `uo-ecsr`. |
| [`litter.rs`](../../../crates/uo-world/src/litter.rs) | What players leave on the ground goes after a while ([RFC-0021](../../rfcs/0021-items-on-the-ground.md) §6). |
| [`live_map.rs`](../../../crates/uo-world/src/live_map.rs) | The land clients walk on, sent while they play ([RFC-0009](../../rfcs/0009-terrain-cells-biomes.md) §8). A client moves its player and draws the world by map files of its own, so land the shard grows or changes is wrong there until it is told. With `crate::ShardConfig::live_map` it asks each client for the hashes of the blocks around its player and sends the ones that differ from its own, nearest first and at most `BLOCKS_PER_TICK` a tick. What the client needs, and in which order, is with the packets (`uo_protocol::LiveMap`). Never saved or logged. |
| [`lodes.rs`](../../../crates/uo-world/src/lodes.rs) | The veins of tier ore a cycle lays on the Labyrinth's first floor ([RFC-0044](../../rfcs/0044-tier-ore-in-veins-and-bodies.md)). The banks of `veins.rs` are the rock of the map, which the floor's chambers have none of, so these are laid there. |
| [`login_guard.rs`](../../../crates/uo-world/src/login_guard.rs) | Limits on password logins ([RFC-0012](../../rfcs/0012-accounts-and-characters.md)): how many Argon2 checks run at once, how many wrong passwords an account or an address may send, and how many accounts an address may create. All of it is kept in memory and starts empty at each boot. |
| [`loot.rs`](../../../crates/uo-world/src/loot.rs) | Loot ([RFC-0023](../../rfcs/0023-combat-and-death.md) §8): what a creature's corpse holds when it dies. |
| [`metal_tiers.rs`](../../../crates/uo-world/src/metal_tiers.rs) | Metal crafting tiers ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7 front 4 & 15): pure data table mapping Steel -> Lythinium -> Iridium -> Mithril directly onto orthogonal `MaterialProps` with zero item-vs-item branches ([RFC-0006](../../rfcs/0006-design-pillars.md) Pillar B1). |
| [`metrics.rs`](../../../crates/uo-world/src/metrics.rs) | What the shard measures about itself ([RFC-0022](../../rfcs/0022-performance-pipeline.md)). |
| [`miasma.rs`](../../../crates/uo-world/src/miasma.rs) | The witch's miasma on Rafdonia ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1) and in the Labyrinth's flooded tunnels ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §2): a player standing in the grey sees the world dimmed. |
| [`minds.rs`](../../../crates/uo-world/src/minds.rs) | Pure fact-driven wake queue, read-only observation digests, model-agnostic providers, and protagonist homeostasis (`RFC-0018` Phases 1–2, `social-world.md` §2 & §5). |
| [`minds/run.rs`](../../../crates/uo-world/src/minds/run.rs) | The minds' part of the tick. |
| [`minds/thinkers.rs`](../../../crates/uo-world/src/minds/thinkers.rs) | The townsfolk who think before they speak to who comes near ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §2 to §5). |
| [`minds/utility.rs`](../../../crates/uo-world/src/minds/utility.rs) | Utility AI, the second of the four layers a mind decides with ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §1). |
| [`mounts.rs`](../../../crates/uo-world/src/mounts.rs) | Riding a pet ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §4). |
| [`movement.rs`](../../../crates/uo-world/src/movement.rs) | Movement: walk requests, steps checked against terrain and stamina, the sequence numbers, resyncs, and telling others who moved. |
| [`noise.rs`](../../../crates/uo-world/src/noise.rs) | What a step sounds like, and which creatures go and see ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §2). |
| [`npc_file.rs`](../../../crates/uo-world/src/npc_file.rs) | The `[[npcs]]` table of a TOML file ([RFC-0026](../../rfcs/0026-people-and-vendors.md)): one person at a post, as the shard's configuration (`uo-server.example.toml`) and the plaza's file (`data/rafdonia/plaza.toml`, `crate::plaza_file`) both write it, and what makes it an `NpcSpawn`. One parser, so the two read every field the same way. |
| [`npcs.rs`](../../../crates/uo-world/src/npcs.rs) | People the shard plays ([RFC-0026](../../rfcs/0026-people-and-vendors.md)): townsfolk with a name, a title, clothes and a trade, who stand around their post and cannot be harmed. A banker opens a player's bank box, a vendor sells its wares and a healer brings ghosts back to life. |
| [`pace.rs`](../../../crates/uo-world/src/pace.rs) | How fast a player steps (issue #576). |
| [`packets_in.rs`](../../../crates/uo-world/src/packets_in.rs) | Packets in: every network event and client packet, routed to the system that handles it. A new packet adds one arm here and its handler in its system's module. |
| [`packets_out.rs`](../../../crates/uo-world/src/packets_out.rs) | Packets out: queueing packets for sessions, and finding the sessions that see a mobile or a spot. |
| [`packs.rs`](../../../crates/uo-world/src/packs.rs) | Pack animals' packs ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1: Rafdonia's beasts of burden; an [RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) follow-up). |
| [`party.rs`](../../../crates/uo-world/src/party.rs) | Parties ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md) §3): players who invite each other, talk on the party line, see each other's real health, stamina and mana, and may let the others loot their corpse. |
| [`pets.rs`](../../../crates/uo-world/src/pets.rs) | Tamed creatures ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §1, §3): a pet goes where its order sends it, and its master gives orders by speech. |
| [`physical_verbs.rs`](../../../crates/uo-world/src/physical_verbs.rs) | Universal physical verbs: `Throw`, `Shove`, `Scrutinize`, `Leap`, `Taunt` and `Grapple` ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §3). |
| [`plans.rs`](../../../crates/uo-world/src/plans.rs) | The plans of the Labyrinth's floors as the shard's content carries them ([RFC-0055](../../rfcs/0055-world-data-out-of-the-binary.md) step 1b): the Crystal Cavern, the Bloody Citadel and the open lands, read from their documents ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §5) and checked together. A plan that makes no sense is refused with its file and the place in it, so no shard opens on it. |
| [`plaza.rs`](../../../crates/uo-world/src/plaza.rs) | Rafdonia's Dimensional Plaza ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2, §6, §7 fronts 6 and 7): the Labyrinth's portals, the townsfolk who serve explorers, and the forge of the town. |
| [`plaza_file.rs`](../../../crates/uo-world/src/plaza_file.rs) | What stands on Rafdonia's plaza and around the city, as `data/rafdonia/plaza.toml` writes it ([RFC-0055](../../rfcs/0055-world-data-out-of-the-binary.md) step 5a): the townsfolk with their wares and their days, the town's anvil and forge, the wares of the city's shops, and the herds. That file owns these numbers; `crate::plaza`, `crate::fauna` and `crate::townsfolk` say what becomes of them. |
| [`poison.rs`](../../../crates/uo-world/src/poison.rs) | Poison ([RFC-0029](../../rfcs/0029-poison-and-paralysis.md)): a poisoned mobile loses hits in pulses until the poison wears off. |
| [`portals.rs`](../../../crates/uo-world/src/portals.rs) | The Labyrinth on the shard ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.2): a new cycle opens on the plaza whenever none is running, a player who steps onto an open portal goes down to the first floor, or from there to the second (`floor2.rs`), and the players a floor's expulsion sends back are shown arriving. Every change is a logged command (`StartLabyrinthCycle`, `StandDescent`, `StandAscent`, `EnterPortal`, `ExpelFloor`); the planners keep nothing. |
| [`rafdonia_structures.rs`](../../../crates/uo-world/src/rafdonia_structures.rs) | Migration bridge from Rafdonia's procedural `Building` (`RFC-0040 §4`) to live BIM-lite `StructurePlan` entities (`RFC-0065` Cycle 8 / Option 2). |
| [`recipes.rs`](../../../crates/uo-world/src/recipes.rs) | What players make by hand, as `data/recipes.toml` writes it ([RFC-0055](../../rfcs/0055-world-data-out-of-the-binary.md) step 5c): the menu of each craft, what each item needs and what it uses up. That file owns these numbers; `crate::crafting`, `crate::blacksmithy` and `crate::alchemy` say what becomes of them. |
| [`reference/guide.rs`](../../../crates/uo-world/src/reference/guide.rs) | The player's guide: what is said, bought, made and worn, and how one stays alive. |
| [`reference/mod.rs`](../../../crates/uo-world/src/reference/mod.rs) | The game described by itself: the pages of `docs/reference/` that `cargo xtask docs` writes ([RFC-0056](../../rfcs/0056-documentation-that-writes-itself.md)), in Portuguese, the language of the shard. |
| [`reference/secrets.rs`](../../../crates/uo-world/src/reference/secrets.rs) | What the game leaves to find out: essences, creatures and metal. For who makes the game. |
| [`regen.rs`](../../../crates/uo-world/src/regen.rs) | Regeneration ([RFC-0023](../../rfcs/0023-combat-and-death.md) §7): hits, stamina and mana come back with time. |
| [`repairs.rs`](../../../crates/uo-world/src/repairs.rs) | The blacksmith ([RFC-0043](../../rfcs/0043-smith-temple-trades-falls-and-the-citadel-exit.md) §4): a player says "consertar" near one and picks a piece of metal gear it wears or carries. The blacksmith names its price and waits: picking the same piece again accepts it, and all the integrity the piece lost comes back for magic stones, as one logged `RepairGear`. Gear that wore to nothing is gone, and no smith brings it back. |
| [`replay.rs`](../../../crates/uo-world/src/replay.rs) | Re-running the logged commands to check that they cause the logged facts again ([RFC-0008](../../rfcs/0008-op-log-ledger.md) invariant 2). |
| [`requests.rs`](../../../crates/uo-world/src/requests.rs) | What a player asks for, however it asks ([RFC-0052](../../rfcs/0052-one-request-one-rule.md)). |
| [`rift.rs`](../../../crates/uo-world/src/rift.rs) | The first rift, the Bloody Citadel ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1, Phase 2): an explorer in the running cycle says "offer" by the monument at the heart of the first floor and gives it `OFFERING` magic stones. A rift opens beside the monument (`OpenRift`), and the citadel's six blood knights and its guardian, the Bloody Castellan, rise in a corner of the same floor. The rules know the guardian by its role in the catalog (`Role::RiftGuardian`), whatever its key. The floor's expulsion closes the rift. |
| [`routines.rs`](../../../crates/uo-world/src/routines.rs) | The day of the townsfolk ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md) §1, layer 2): when each keeps its post, eats and sits with the others at the inn, runs an errand and sleeps. |
| [`rubble.rs`](../../../crates/uo-world/src/rubble.rs) | What bars a tunnel that fell in ([RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §1), and clearing it. |
| [`rule_keys.rs`](../../../crates/uo-world/src/rule_keys.rs) | What the shard's rules know a creature, a townsperson or a collective by ([RFC-0053](../../rfcs/0053-a-name-is-only-text.md)): a `RuleKey`, never its name. This file reads the keys the configuration gives and hands one, once, to whoever a save from before the keys holds. |
| [`senses.rs`](../../../crates/uo-world/src/senses.rs) | What somebody makes out, and what it sees only as a shape ([RFC-0041](../../rfcs/0041-embodied-senses-scale-and-physical-verbs.md) §2, `Senses`). |
| [`session.rs`](../../../crates/uo-world/src/session.rs) | Sessions: account login, the relay to the game server, characters (create, pick, delete), entering the world, and leaving it. |
| [`sheets.rs`](../../../crates/uo-world/src/sheets.rs) | What the windows on an explorer hold (`windows.rs`, [RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §8 phase 3): how it stands, the species its account knows and the explorers that died for good. The same as `bestiary.rs` says in text, laid out in lines and turned a page at a time. |
| [`skills_catalog.rs`](../../../crates/uo-world/src/skills_catalog.rs) | Declarative 2-layer skills catalog loader and validator ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| [`skills_ext.rs`](../../../crates/uo-world/src/skills_ext.rs) | Server-side `0xBF 0x4E57` (`skills_ext`) streaming and progressive-discovery state ([RFC-0046](../../rfcs/0046-original-skills-catalog.md) Phase C). |
| [`sky.rs`](../../../crates/uo-world/src/sky.rs) | The sky ([RFC-0024](../../rfcs/0024-a-world-to-walk.md) §2): the world's clock, day and night light, and the season. |
| [`smelting.rs`](../../../crates/uo-world/src/smelting.rs) | Smelting (basic parity front 15, [RFC-0028](../../rfcs/0028-gathering-and-crafting.md) §4): iron ore into ingots at a forge. |
| [`spatial.rs`](../../../crates/uo-world/src/spatial.rs) | The shard's side of the `SpatialQuery` port (`uo-ecsr`): which implementation answers. |
| [`speech.rs`](../../../crates/uo-world/src/speech.rs) | Speech: what players say, who hears it, and lines the shard tells a mobile. |
| [`stables.rs`](../../../crates/uo-world/src/stables.rs) | The stablemaster and pets' names ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §5 and §6). |
| [`stacks.rs`](../../../crates/uo-world/src/stacks.rs) | Stacks ([RFC-0025](../../rfcs/0025-gold-stacks-weight-bank.md) §1): which items stack, and which stack a drop joins. |
| [`stand_in.rs`](../../../crates/uo-world/src/stand_in.rs) | Land for a shard that has no client data: tile data made up in memory, a test aid for load runs and tests. The island and the Labyrinth's floors are the shard's own and grow from a seed (`crate::open_rafdonia`); of a UO install they need only what each tile is, and this stands in for it, so that walls stop steps, paths and sight where no install can be. |
| [`state.rs`](../../../crates/uo-world/src/state.rs) | The shard's state: sessions, pending logins, persistence and the `ShardState` that every system extends with its own `impl ShardState` block in its own module. |
| [`status.rs`](../../../crates/uo-world/src/status.rs) | Status, names and skills ([RFC-0015](../../rfcs/0015-skills.md), [RFC-0016](../../rfcs/0016-names-paperdolls-status.md)): status bars and gumps, single-click names, paperdolls, skill and stat locks. |
| [`stones.rs`](../../../crates/uo-world/src/stones.rs) | Paying in magic stones ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.1): the temple's fee, the Crown's tax and the monument's offering all take units from the piles in the payer's backpack. `ledger.rs` picks them; whoever pays shows the payment here, so a stone that left the world never stays on a screen. |
| [`structures.rs`](../../../crates/uo-world/src/structures.rs) | Buildings of rooms on the shard ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §7): a `data/places/` building document becomes the command that raises it, and the rooms whose walls broke find out how far they are still shut off. |
| [`taming.rs`](../../../crates/uo-world/src/taming.rs) | Animal Taming ([RFC-0032](../../rfcs/0032-taming-pets-and-mounts.md) §2, basic parity front 13). |
| [`targeting.rs`](../../../crates/uo-world/src/targeting.rs) | The target cursor (basic parity front 8): whatever asks "on what?" sends `0x6C` and waits for the player's pick. |
| [`taxes.rs`](../../../crates/uo-world/src/taxes.rs) | The annual residence tax ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §9): every residence year an explorer owes the Crown of Rafdonia `ANNUAL_TAX` magic stones, and pays them to the Crown's collector. |
| [`tester_box.rs`](../../../crates/uo-world/src/tester_box.rs) | The tester's box, a test aid rather than UO parity: a wooden box by the birth tile with a bag for each thing to try and a pile of gold, and an anvil and a forge beside it. A fresh character can try crafting, gathering, smelting, healing, potions, food, weapons, armor, vendors and the bank without harvesting, buying or looting first. |
| [`testimony.rs`](../../../crates/uo-world/src/testimony.rs) | What players say of each other ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §7): "Ana matou Beto" ("Ann murdered Bob") said aloud is that player's word, true or not, and whoever hears it holds the tale. |
| [`threat.rs`](../../../crates/uo-world/src/threat.rs) | Threat ([RFC-0051](../../rfcs/0051-threat-and-how-creatures-fight.md)): the stat every mobile has, player and enemy alike, and whom a creature fights because of it. |
| [`tick.rs`](../../../crates/uo-world/src/tick.rs) | The deterministic tick: the loop that paces it, the systems it runs in order, and how commands and the facts they cause reach the op-log. |
| [`tooltips.rs`](../../../crates/uo-world/src/tooltips.rs) | Tooltips (`0xD6`, [RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §3): what a player reads of an item, a creature or a person it points at. |
| [`townsfolk.rs`](../../../crates/uo-world/src/townsfolk.rs) | Who serves in the city's buildings ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §1, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §4): the keeper of every shop and public building the island grows, the sign by its door and the anvil and forge of its smithies. |
| [`trade.rs`](../../../crates/uo-world/src/trade.rs) | Secure trade between two players ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md) §1–§2): the window both players drop items in, tick to accept, and close to cancel. |
| [`uses.rs`](../../../crates/uo-world/src/uses.rs) | Using things by double-clicking them (basic parity front 8). |
| [`veins.rs`](../../../crates/uo-world/src/veins.rs) | Where the metal tiers are mined ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §3.3, provisional numbers of 2026-12-23). |
| [`vendors.rs`](../../../crates/uo-world/src/vendors.rs) | Vendors ([RFC-0026](../../rfcs/0026-people-and-vendors.md) §4, §6): people the shard plays who sell wares for gold, and buy back what they list. |
| [`view.rs`](../../../crates/uo-world/src/view.rs) | What each player sees ([RFC-0014](../../rfcs/0014-mobiles-in-view.md), [RFC-0021](../../rfcs/0021-items-on-the-ground.md)): mobiles and items entering and leaving view, and how they are drawn. |
| [`wake_sleep.rs`](../../../crates/uo-world/src/wake_sleep.rs) | Wake-on-demand and sleep-when-quiet lifecycle for buildings, plus ephemeral open-air plumes ([RFC-0067](../../rfcs/0067-one-language-for-places.md) §7, Emenda 1 §3). |
| [`weapons.rs`](../../../crates/uo-world/src/weapons.rs) | Weapons ([RFC-0023](../../rfcs/0023-combat-and-death.md) §7): what the item a mobile wields does in a fight. |
| [`weather.rs`](../../../crates/uo-world/src/weather.rs) | Weather ([RFC-0024](../../rfcs/0024-a-world-to-walk.md) §3): rain and snow over the island. |
| [`weight.rs`](../../../crates/uo-world/src/weight.rs) | Carried weight and gold ([RFC-0025](../../rfcs/0025-gold-stacks-weight-bank.md) §2). |
| [`wilds.rs`](../../../crates/uo-world/src/wilds.rs) | Where things stand on the Labyrinth's second floor ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) §2), read from its plan, the open lands: which region each way down from the first floor leads to, the tiles explorers arrive at there, and the nests of each species. Where they arrive, that way's lower end stands too, and leads back up to it ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md) §4). |
| [`windows.rs`](../../../crates/uo-world/src/windows.rs) | The windows the shard draws on a client that can ([RFC-0010](../../rfcs/0010-server-driven-ui-and-client-fork.md) §2, `Capabilities::UI_TREE`). |
| [`words.rs`](../../../crates/uo-world/src/words.rs) | The words players say to the shard ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §3): Brazilian Portuguese, its language, first, and English besides. Nobody has to type an accent: "Saldo", "essência" and "essencia" are heard the same. |

## Numbers

The constants of each file, as it writes them. To change one, change it there. A tick is a twentieth of a second.

### `accounts.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_CREDENTIAL_LEN` | `30` | The longest account name or password a login packet carries (`0x80` and `0x91` give each 30 bytes). |

### `alchemy.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ALCHEMY` | `uo_types::skill_ids::ALQUIMIA_AGUA_MAGICA` | Catalog id of `alquimia_agua_magica` ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)), the alchemist's skill. |
| `MORTAR_GRAPHIC` | `0x0E9B` | Graphic of the mortar and pestle (ModernUO `MortarPestle`). |

### `alloys.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `IRON` | `2` | Iron ingots in a steel ingot. |
| `LOGS` | `1` | Logs burnt for a steel ingot. |

### `appearance.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MIN_NAME_LEN` | `2` | Shortest character name. |
| `MAX_NAME_LEN` | `16` | Longest character name. |
| `MAX_NAME_WORDS` | `3` | Most words in a character name. |
| `SHIRT` | `0x1517` | Shirt graphic every human and elf starts in. |
| `LONG_PANTS` | `0x1539` | Long pants for men. |
| `SKIRT` | `0x1516` | Skirt for women. |
| `MAX_STARTING_SKILL` | `50` | Highest value one starting skill may take on the creation screen. |

### `armor.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ODDS` | `10_000` | Rolls are counted out of this many. |

### `bearings.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LOOK_TICKS` | `20` | Ticks between two looks at who stands where it should not: a second. |
| `NOTICES` | `10` | How near somebody notices who comes into a private room of theirs, in tiles. |
| `PATIENCE` | `300` | Ticks a stranger is given to leave before it is told again. |

### `blacksmithy.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BLACKSMITH` | `uo_types::skill_ids::FORJA_LAMINAS` | Catalog id of `forja_laminas`, the smith's skill ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `HAMMER_GRAPHIC` | `0x13E3` | Graphic of the smith's hammer. |
| `ANVIL_REACH` | `2` | How far, in tiles, the anvil and the forge may be (ModernUO's range of 2). |
| `NOT_NEAR_CLILOC` | `1_044_267` | Cliloc "You must be near an anvil and a forge to smith items." |

### `blast.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HEARD_BEYOND` | `6` | How many tiles past its radius a blast is heard to break a wall. |
| `BLAST_Z_BELOW` | `15` | Vertical reach (in UO Z) around a blast center that catches walls on the same level. |
| `BLAST_Z_ABOVE` | `15` |  |

### `breaches.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MENDED_AFTER` | `24 * 6_000` | Ticks from the first blow until masons have put a wall up again: a day of the world. |
| `LOOK_TICKS` | `5` | Ticks between two looks at the holes. |

### `catalog.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SCHEMA` | `1` | The one schema this code reads. |
| `ESSENCE_GRAPHIC` | `0x1F1C` | Graphic of an essence lying on the ground, unless its entry names another. |
| `MOST_SIZE` | `100` | The most one essence adds to its holder's size, or takes from it, in percent. |
| `CHANCE_BASIS_POINTS` | `10_000` | An artifact's chance is in hundredths of a percent: at most certain. |

### `cavern.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MARGIN` | `4` | How far from a chamber's walls whatever is put in it stays, in tiles. |
| `CLEAR_OF_NESTS` | `24` | How far explorers arrive from any nest, more than, in tiles ([RFC-0045](../../rfcs/0045-labyrinth-floor-size-nests-and-exits.md), invariant 2). |
| `LANDING_DRAWS` | `1_024` | How many tiles are drawn for one an explorer can arrive on. About one in twenty-five will do. |

### `city_fire.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HEAT_IN_AIR` | `24_000_000` | By how many thousandths of a degree a unit of heat warms a cubic decimetre of air in a tick. |
| `HEAT_TO_SMOKE` | `4` | Units of heat that come with one of smoke. |
| `HOUSES_A_TICK` | `1` | How many houses go up in the world in one tick, and how many walls leave the map: when a whole street burns the rest waits for the next tick, and none runs long (20 fires within [RFC-0067](../../rfcs/0067-one-language-for-places.md)'s 5 ms). |
| `WALLS_A_TICK` | `4` |  |
| `TRIED_AGAIN_AFTER` | `100` | How long a house that could not go up is left alone before that is tried again: 5 s. |
| `HEAT_KEPT` | `20 * 450` | The most heat kept for a room whose house waits for its turn: what one thing gives off in a second at its hottest. |

### `collapse.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `COLLAPSE_WARNING_TICKS` | `20` | Warning delay between losing support and top-down collapse (1 s at 20 TPS). |
| `DEBRIS_DAMAGE` | `200` | Secondary damage dealt by falling debris to adjacent intact walls. |
| `FALL_DAMAGE_PER_STOREY` | `15` | Fall damage per storey dropped when an upper cell collapses beneath a mobile. |

### `combat.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MELEE_REACH` | `1` | How far a melee blow reaches, in tiles (Chebyshev). |
| `CHASE_RANGE` | `12` | A creature gives up on a combatant further than this, in tiles (Chebyshev). |
| `ANKH_RANGE` | `2` | A ghost within this many tiles of an ankh comes back to life ([RFC-0023](../../rfcs/0023-combat-and-death.md) §6). |
| `CORPSE_DECAY` | `6_000` | Ticks a corpse lies before it decays: 5 minutes at 20 ticks a second. |
| `MIN_HIT_CHANCE` | `200` | The least chance to hit, out of `ODDS` (2 %). |
| `SWING_PACE_PERCENT` | `50` | How fast every mobile swings, in percent of ModernUO's pre-AOS pace: at 50 a swing takes twice as long. A shard choice, not parity: fights last long enough to follow. |

### `command.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_MIND_STALENESS_TICKS` | `50` | Maximum age (in simulation ticks) of an `ObservationDigest` before a `GameCommand::MindAct` is rejected as `CommandRejection::StaleMindCommand`. |

### `containers.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BACKPACK` | `0x0E75` | The backpack every character wears (layer `0x15`). |
| `REACH` | `2` | How far, in tiles, a player may reach to open or fill a container on the ground. |
| `OPEN_RANGE` | `3` | How far, in tiles, a container on the ground, or on a pack animal, stays open once it is: up to here `dss-client` keeps its gump (`MAX_CONTAINER_OPENED_ON_GROUND_RANGE`). |

### `context_menu.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `POCKETS` | `3` | How many containers deep in the backpack a tool or a bandage is still at hand. |

### `crafting.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CARPENTRY` | `uo_types::skill_ids::CARPINTARIA` | Catalog id of `carpintaria` ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `CRAFT_DELAY_TICKS` | `25` | Ticks one craft takes: ModernUO's craft delay of 1.25 s at 20 ticks a second. |
| `CRAFT_GUMP` | `0x4E54_4346` | Gump id of the craft menu, the same on every open so an answer can be told apart. |
| `MAX_DEPTH` | `8` | How deep into bags inside the backpack resources are looked for. |
| `LABEL_COLOR` | `0x7FFF` | The menu's text colour, a 15-bit white (ModernUO `LabelColor`). |
| `MENU_AT` | `(50, 50)` | Where the menu opens on the screen. |
| `CREATED` | `1_044_154` | Cliloc "You create the item." |
| `FAILED_LOST` | `1_044_043` | Cliloc "You failed to create the item, and some of your materials are lost." |
| `NO_SKILL` | `1_044_153` | Cliloc "You don't have the required skills to attempt this item." |
| `NOTHING_YET` | `1_044_165` | Cliloc "You haven't made anything yet." |

### `creatures.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WAKE_RANGE` | `crate::DEFAULT_AOI_RANGE + 6` | A creature moves only while a player is within this many tiles of it: a few tiles past the view range, so one that walks into view is already moving, and the rest of the world costs no path searches and no op-log rows. |
| `SPAWN_PERIOD` | `200` | How often the spawner tops the rules up, in ticks (10 s at 20 Hz). It also runs on the first tick after boot. |
| `STEP_PERIOD` | `8` | Ticks between two steps of a walking creature: 400 ms a tile, a player's walking pace. |
| `LONG_WAY` | `12` | From how far, in tiles, an errand is a long one. |
| `MAX_SEARCHES_PER_TICK` | `4` | Most paths searched in one tick, so a crowd waking up together cannot stall the loop. |
| `WANDER_PATH_NODES` | `256` | Node budget of one wander path search (about 1 ms on Felucca); a goal further than that is given up and the creature rests instead. |
| `ERRAND_PATH_NODES` | `2_048` | Node budget of the path of one who goes somewhere on purpose (`routines.rs`), which is a few times a day: across the plaza and round what stands on it. |
| `SPAWN_PATH_NODES` | `1_024` | Node budget of the check that a new creature's tile can be walked to from its home. |
| `SPAWN_TRIES` | `6` | Tiles tried for one of those: most are walked to at once, and a cycle's births must not stall the tick. |
| `TILE_DRAWS` | `16` | Tiles drawn for one a creature can stand on, where it rises and where it wanders to: rock and water fill half of some chambers. |
| `NEAR_GOAL` | `32` | A goal no further than this is taken before any other: past it a search seldom gets round the walls between. |
| `MAX_SPAWNS_PER_TICK` | `8` | Most creatures spawned in one tick, each with one path check: a boot or a large refill is spread over the next ticks instead of holding up player commands. |
| `FLEE_RANGE` | `4` | A timid creature runs from a player who comes this close, in tiles (Chebyshev). |
| `AGGRO_RANGE` | `8` | An aggressive creature attacks a living player who comes this close, in tiles (Chebyshev). Inside `crate::combat::CHASE_RANGE`, so the creature chases what it picks. |
| `FLEE_DISTANCE` | `6` | How far a fleeing creature aims to get from where it was startled, in tiles. It may run this far past its home range; once it has rested it wanders back. |
| `RUN_PERIOD` | `4` | Ticks between two steps of a running creature: 200 ms a tile, a player's running pace. |
| `REST_MIN` | `20` | A creature rests between `REST_MIN` and `REST_MIN + REST_SPAN - 1` ticks between walks. |
| `REST_SPAN` | `80` |  |
| `LISTEN_PERIOD` | `20` | Ticks before a creature that went to see what made a sound heeds another: one second. |

### `doors.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WOODS` | `[DOOR, 0x06B5, 0x06D5, 0x06E5]` | What a shut leaf looks like: dark, medium, light and strong wood, the first of the sixteen graphics each comes in. |
| `DOOR` | `0x06A5` | The first graphic of the first wood. |
| `STANDS_OPEN` | `200` | Ticks a door stands open: 20 seconds, as in the classic game. |
| `REACH` | `2` | How near a door one opens it from. |
| `OPENS` | `0x00EA` | The sounds of a wooden door. |
| `SHUTS` | `0x00F1` |  |

### `essences.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ESSENCE_CAST_WINDUP_TICKS` | `4` | Brief wind-up ticks before an essence active lands: 0.2 s at 20 Hz, interruptible by `Shove`, `Throw`, or damage (poison's too) via `ShardState::interrupt_execution`. |
| `FIXED_EFFECT_SPEED` | `5` | The speed sent with an effect that stays in place. The client reads none for it: each frame shows for 50 ms, times the interval `animdata.mul` gives its graphic. |
| `GLOW` | `(0x373A, 16)` | The glow around a caster, and how long its animation is in the client's 50 ms: 16 frames. |
| `FIZZLE` | `(0x3735, 30)` | The smoke of a creature's cast that comes to nothing, and its sound (ModernUO `DoFizzle`). |
| `FIZZLE_SOUND` | `0x005C` |  |
| `RECOIL` | `(0x374A, 15)` | The recoil of an untamed essence: 15 frames. |
| `MENDING_DURATION` | `32` | How long a mending essence's graphic (`0x376A`) plays: 16 frames of twice the time. |

### `exchange.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `EXCHANGE_RANGE` | `4` | How near an `ExchangeBroker` a player must stand to exchange stones. |

### `fauna.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `INTO_THE_WILD` | `12` | How far past the first wild tile a herd grazes, when the ring is that wide. |
| `SEARCH` | `1_200` | How far from the plaza a search for the wild ring gives up. |

### `feats.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `UNFALLEN_CYCLES` | `3` | Cycles in a row with no fall that make a feat, and as many more the next. |
| `SLAYER_KILLS` | `10` | The kills of one species that make a feat are this, then ten times that, and so on. |

### `field_of_view.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CONE_DEGREES` | `144` | How wide one sees, in degrees: Project Zomboid's for a rested person by day. |
| `CONE_COS2` | `95` | `CONE_DEGREES` as the squared cosine of half of it, per mille, for the simulation has only integers. |
| `NEAR_TWICE` | `7` | Twice how far, in tiles, one notices somebody whatever way one looks: 3.5 tiles. |
| `NEAR_TWICE_KEPT` | `9` | `NEAR_TWICE` for somebody already on the screen, who has to go a tile further to leave it: whoever paces along the edge does not blink. |

### `fight_numbers.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `THREAT_WINDOW` | `200` | Swings are weighed over this long: 10 s. |
| `THREAT_CASTS` | `2` | Casts of its best strike a caster's threat counts, as long as its soul power pays for one. |
| `THREAT_HITS` | `10` | Max hits that weigh one point of threat. |
| `THREAT_ARMOR` | `4` | Armor rating that weighs one point of threat. |
| `THREAT_FRESH` | `20` | How long a reckoned threat is good for: 1 s. |
| `GRUDGE_PER_PERCENT` | `2` | Points of grudge a creature holds for each percent of its max hits someone took. |
| `GRUDGE_FADE` | `400` | How long a grudge nobody feeds takes to fade away: 20 s. |
| `HEALER_PERCENT` | `50` | What healing its foe is worth to a creature, in percent of what the same hits taken from it are. |
| `TAUNT_GRUDGE` | `60` | Points of grudge for a taunt. |
| `GRAPPLE_GRUDGE` | `15` | Points of grudge for being taken hold of. |
| `CASTER_POINTS` | `40` | Points a caster is worth more to the most cunning creature. |
| `CASTER_MEMORY` | `200` | How long after a cast its caster is known for one: 10 s. |
| `WOUNDED_POINTS` | `20` | Points someone nearly down is worth more to the most cunning creature. |
| `WOUNDED_PERCENT` | `30` | Nearly down: less than this share of its hits left, in percent. |
| `CUNNING_PER_INT` | `2` | Cunning, in percent, for each point of Intelligence, and its bounds. |
| `CUNNING` | `[20, 100]` |  |
| `TILE_POINTS` | `8` | Points each tile of distance takes off. |
| `CROWD` | `3` | Creatures that fight one foe before the next one looks for another. |
| `CROWD_POINTS` | `12` | Points each creature past `CROWD` takes off. |
| `THINK_PERIOD` | `10` | How often a fighting creature looks for a better foe: twice a second. |
| `TURN_POINTS` | `15` | How many points better another foe must be for a creature to turn on it. |
| `TURN_HOLD` | `40` | How long a creature that turned stays on its new foe: 2 s. |
| `TAUNT_HOLD` | `120` | How long a taunted creature stays on its taunter: 6 s. |
| `WINDUP` | `30` | Ticks a creature winds up a cast, in plain sight, before it lands: 1.5 s, and 2.5 s for the Deathfiend and the Castellan. Someone who sees it has that long to break it or to get away. |
| `CHIEF_WINDUP` | `50` |  |
| `GOBLIN_RECHARGE` | `240` | Ticks between two casts of the same creature: 12, 8, 10 and 8 s. |
| `GNOME_RECHARGE` | `160` |  |
| `GHOUL_RECHARGE` | `200` |  |
| `CHIEF_RECHARGE` | `160` |  |
| `GHOUL_DRAINS_BELOW` | `60` | A ghoul drains whoever it fights once it has less than this share of its hits, in percent. |
| `CASTERS_AT_ONCE` | `2` | Most creatures that wind up a cast at the same foe at once. |
| `CHASE_PERIOD` | `4` | Ticks between two steps of a creature after its foe: 200 ms a tile, a player's running pace. |
| `REACTION` | `[4, 12]` | Ticks a creature takes to act once it notices somebody: from the first to the second, each its own, so that a pack does not move as one. |
| `CHASE_PATH_NODES` | `512` | Node budget of one search for a way around what stands between a creature and its foe (about 1.5 ms), and the most searches in one tick for all of them. |
| `CHASE_SEARCHES` | `2` |  |
| `SEARCH_PERIOD` | `20` | How long a creature waits before it searches again: 1 s. |
| `SEARCHES` | `2` | Searches that find no way before a creature gives its foe up as out of reach. |
| `STALE_WAY` | `2` | How far a foe moves from where a way leads before the way is searched again. |
| `WAIT_PERIOD` | `10` | How often a creature with no room beside its foe looks for some: half a second. |
| `CROWD_TILES` | `64` | Most tiles it looks at to get round a crowd. |
| `PATIENCE` | `5` | Times a creature waits for others to make room before it squeezes past them. |
| `SHUN` | `200` | How long a creature leaves alone someone it could not reach: 10 s. |
| `ROUT_PERCENT` | `25` | A creature with less than this share of its hits left may lose its nerve, in percent. |
| `ROUT_ODDS` | `60` | How likely one that faces a greater threat than its own then runs, in percent. |
| `ROUT_TICKS` | `40` | How long it runs before it turns to fight again: 2 s. |
| `NERVE` | `1_200` | How long it stays once it ran: 1 minute. |
| `FIGHT_LEASH` | `24` | How far past its home range a creature fights, unless somebody hurts it there. |
| `LEASH_CALM` | `100` | How long after its last wound a creature that far from home goes back: 5 s. |
| `CALL_RANGE` | `6` | A wounded creature calls others of its kind this near, this many at most. |
| `CALL_MOST` | `3` |  |
| `CALL_GRUDGE` | `10` | Points of grudge a call is worth to who answers it. |
| `CALL_PERIOD` | `200` | How long before the same creature calls again: 10 s. |

### `filling.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ITEMS_PER_TICK` | `128` | Ground items one client is shown or relieved of in a tick; an item is one packet, a dressed corpse three. At 20 ticks a second plain items are some 60 KB/s, which a slow line still carries, and 5000 of them take two seconds. |

### `fire_sight.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FLAME_SERIALS` | `0x7D00_0000` | The first serial of a flame. The world hands out item serials upward from `0x4000_0000` and never gets here; the boxes of trades begin where the flames end. |
| `FLAMES` | `0x0100_0000` | How many serials flames have, before they are used again. |
| `FLAME_GRAPHIC` | `0x398C` | The art of a flame, the fire field: it gives light, and one walks through it. |
| `SMOKE_GRAPHIC` | `0x3728` | The art of a puff of smoke. |
| `PUFF_FRAMES` | `20` | How long a puff lasts, in frames of 50 ms. |
| `LISTED_EVERY` | `5` | Ticks between two looks at what burns. |
| `ROUND` | `20` | Ticks between two looks of the same player: 1 s. More while others wait for their turn, fewer when something new catches fire. |
| `PUFF_EVERY` | `2 * ROUND` | Ticks between two puffs from the same doorway, on one screen. |
| `LINES_PER_TICK` | `64` | How many places all players together look at in a tick. |
| `FLAMES_ON_SCREEN` | `32` | How many flames one screen has, the nearest. |
| `PUFFS_AT_ONCE` | `8` | How many puffs one screen gets at once, the nearest. |

### `floor1.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DROP_P0_BASIS_POINTS` | `100` | `p0`, the drop chance of a species' first kill, in hundredths of a percent: 1%. |
| `DROP_K` | `20` | `K`, the kills of one species that double the drop chance. |
| `DROP_CAP_BASIS_POINTS` | `500` | The drop chance never passes this, in hundredths of a percent: 5%. |
| `ESSENCE_FADE_TICKS` | `6_000` | How long an essence lies on the floor before it fades: 5 minutes at 20 Hz. |
| `TRIES` | `8` | Seeds tried for a cycle's floor before it takes the shape the shard opened it with. Of two thousand tried by hand none was refused. |
| `VEINS` | `4` | How many veins a cycle lays on the first floor. Their metals follow the shares of the floor's rock, iron left out (`veins.rs`). |
| `ECHO_PER_DEATH` | `3` | How many of the species that rises where explorers died (`Role::Echo`, [RFC-0040](../../rfcs/0040-declarative-dungeons-and-procedural-regeneration.md) §3) each death brings, and the most that rise in one chamber. Provisional. |
| `ECHO_MOST` | `12` |  |

### `food.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `TICKS_PER_SECOND` | `20` | Simulation ticks a second. |
| `HUNGER_DECAY_TICKS` | `5 * 60 * TICKS_PER_SECOND` | Ticks between two steps of hunger for the players online (ModernUO: 5 minutes). |
| `HEAL_POTION_DELAY_TICKS` | `10 * TICKS_PER_SECOND` | Ticks before a heal potion can be drunk again after one (ModernUO: 10 seconds). |
| `HEAL_POTION_HITS` | `(6, 20)` | Hits a heal potion heals (ModernUO `HealPotion` before Age of Shadows). |
| `REFRESH_PERCENT` | `25` | Share of the stamina pool a refresh potion gives back, in percent. |
| `DRINK_SOUND` | `0x2D6` | Sound of drinking (ModernUO `PlayDrinkEffect`). |
| `EAT_SOUND` | `0x3A` | First of the three eating sounds (ModernUO plays `0x3A`, `0x3B` or `0x3C`). |
| `EAT_ACTION` | `34` | The eat-and-drink action of a human body, 5 frames (ModernUO `Animate(34, 5, ...)`). |
| `CURE_SOUND` | `0x1E0` | Sound of a cure (ModernUO `PlaySound(0x1E0)`). |

### `footwork.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FLOOR_HEIGHT` | `16` | Two mobiles this far apart in height are on different floors. |
| `FEARLESS` | `[ 0x0003, 0x0009, 0x0018, 0x001A, 0x0032, 0x0038, 0x0039, 0x0099, 0x009A, ]` | Bodies that never lose their nerve: the undead and the demons. |

### `fragment.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STARTER_CHARGES` | `3` | Readings a new stone holds (provisional). |
| `LOOKBACK_TICKS` | `6_000` | How far back a reading reaches: five minutes at 20 ticks a second (provisional). |
| `RADIUS` | `6` | Tiles around the reader a reading covers (provisional). |
| `AT_ONCE` | `2` | Readings that run at the same time at most; the others wait their turn. |
| `MAX_LINES` | `8` | Lines a reading shows at most: the newest. |
| `MAX_DEPTH` | `128` | Containers in containers looked through at most. |
| `TICKS_PER_MINUTE` | `1_200` | Ticks in a minute, for how long ago something happened. |

### `fragment/past.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STOREY` | `20` | Height between two floors of a building. |

### `gains.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `TACTICS` | `skill_ids::TATICA_COMBATE` | Catalog id of `tatica_combate`, which scales damage and is checked by every blow that lands. |
| `WRESTLING` | `skill_ids::BRIGA` | Catalog id of `briga`, the skill of bare hands. |
| `SKILL_DECAY_IDLE_TICKS` | `7 * 24 * 60 * 60 * 20` | Ticks a mastered skill stays idle before softening by 0.1 (7 days at 20 TPS, provisional). |
| `SKILL_DECAY_CHECK_INTERVAL` | `60 * 20` | How often the shard checks online players for unused mastery decay (1 minute at 20 TPS). |
| `ODDS` | `10_000` | Odds are counted out of this many. |
| `MIN_GAIN_CHANCE` | `100` | The least chance to gain from a use, out of `ODDS` (1 %). |
| `EASY_GAINS_BELOW` | `100` | Below this base (`10.0`), every use gains, 1 to 4 tenths at a time. |
| `STAT_GAIN_DELAY` | `10 * 60 * 20` | Ticks a stat waits after a roll to gain before it may roll again: 10 minutes at 20 ticks a second, the pre-ML delay. |
| `SURE_STAT_GAIN` | `33_300` | Thousandths of a gain point that make a stat gain a sure thing (`33.3`). |

### `gossip.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GOSSIP_TICKS` | `200` | How often the townsfolk look for somebody to tell something: 10 s. |
| `ON_ONES_MIND` | `50` | How many tales one of the townsfolk thinks of telling unasked: the most salient. Whoever asks it for news hears of the others. |
| `SETTLED_AT_ONCE` | `8` | On how many tales whoever speaks for a town makes up its mind in one round. |
| `NEWS_RANGE` | `4` | How near one of the townsfolk somebody stands to ask it for news. |

### `grapple.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HOLD_PERIOD` | `20` | Ticks between two payments of a hold: one second at 20 Hz. |

### `guards.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GUARD_LINGER` | `200` | Ticks a guard stays with no one to fight before it leaves: 10 seconds. |
| `GUARD_BODY` | `0x0190` | A guard's body: a man. |
| `GUARD_HUE` | `0x83EA` | A guard's skin hue. |

### `guide.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HOW_I_STAND` | `40` | The button on the Labyrinth's page that answers as `[progress` does. |
| `MINUTE` | `1_200` | Ticks in a minute, at 20 a second. |
| `WARNINGS` | `[10, 5, 1]` | How long before a floor closes whoever is on it is warned, in minutes. |
| `HELP_RANGE` | `4` | How near someone must be to be the one asked for "help". |

### `harvest.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LUMBERJACKING` | `uo_types::skill_ids::CORTE_MADEIRA` | Catalog id of `corte_madeira`, the lumberjack's skill ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `MINING` | `uo_types::skill_ids::MINERACAO_COMUM` | Catalog id of `mineracao_comum`, the miner's skill ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `HARVEST_DELAY_TICKS` | `32` | Ticks one harvest takes: ModernUO's `EffectDelay` of 1.6 s at 20 ticks a second. |
| `SWING_FRAMES` | `5` | Frames of a harvest's swing (ModernUO `HarvestSystem.DoHarvestingEffect`). |
| `TICKS_PER_MINUTE` | `60 * 20` | Simulation ticks in a minute. |
| `CAVE_STATICS` | `(0x053B, 0x054F)` | Cave floor statics that hold ore (ModernUO `Mining._mountainCaveStaticTiles`). Rafdonia has rock of its own too (`crate::veins::island_rock`). |

### `healing.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HEALING` | `uo_types::skill_ids::PRIMEIROS_SOCORROS` | Catalog id of `primeiros_socorros`, the skill that bandages people ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `ANATOMY` | `uo_types::skill_ids::DIAGNOSTICO_MEDICO` | Catalog id of `diagnostico_medico`, Anatomy's stand-in, which adds to a bandage's heal on people. |
| `VETERINARY` | `uo_types::skill_ids::VETERINARIA` | Catalog id of `veterinaria`, the skill that bandages animals and monsters. |
| `ANIMAL_LORE` | `uo_types::skill_ids::BESTIARIO_FERAS` | Catalog id of `bestiario_feras`, Animal Lore's stand-in, which adds to a bandage's heal on animals and monsters. |
| `BANDAGE_RANGE` | `1` | How far, in tiles, the patient may be from the healer, when it starts and when it ends. |
| `TICKS_PER_TENTH` | `2` | Simulation ticks in a tenth of a second (20 ticks a second). |
| `CURE_SKILL` | `600` | Skill, in tenths, that both the healer's primary and secondary skill need to cure poison with a bandage (60.0). |

### `hearsay.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MOST_SHOWN` | `80` | The most tales `[tales` shows: ten pages of them, the last told first. |
| `MOST_LINES` | `8` | The most tales told in system messages, where there are no pages to turn. |
| `NAMED` | `3` | How many people a tale is said to come from by name. Of the others it says how many. |

### `hiding.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HIDING` | `uo_types::skill_ids::FURTIVIDADE_SOMBRAS` | Catalog id of `furtividade_sombras`, Hiding's stand-in ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `SKILL_DELAY_TICKS` | `200` | Ticks before the next skill use after a full try (ModernUO 10 s). |
| `SHORT_DELAY_TICKS` | `20` | Ticks before the next skill use after a try cut short by a fight (ModernUO 1 s). |
| `HIDDEN_HUE` | `0x01F4` | Hue of a try that hid the player, over the player's head (ModernUO `0x1F4`). |
| `FAILED_HUE` | `0x0022` | Hue of a failed try over the player's head (ModernUO `0x22`). |
| `USABLE` | `[HIDING, ANIMAL_TAMING]` | The catalog skills that `ShardState::use_skill_of` does something for, ascending. The rest work by themselves, or through what the player does. |

### `inn_temple.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `INN_REST_TICKS` | `144_000` | How long an explorer rests by the innkeeper for one charge: one in-game day, 2 real hours at 20 Hz ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.2's example). Provisional. |
| `INN_TEMPLE_RANGE` | `4` | How near the innkeeper or the priest an explorer must be. |

### `items.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_PLACEMENTS_PER_TICK` | `32` | Most items placed in one tick: a boot with many placements is spread over the next ticks instead of holding up player commands. |

### `knockout.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `EXECUTE_CAST_TICKS` | `100` | How long an execution is cast before it lands: 5 s at 20 Hz ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §6.1). |

### `law.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CRIMINAL_TICKS` | `2_400` | Ticks a criminal act keeps its doer a criminal: 2 minutes at 20 ticks a second, renewed by each new act (ModernUO `Mobile.ExpireCriminalDelay`). |
| `WITNESS_RANGE` | `24` | How far from its doer a deed is seen, in tiles ([RFC-0038](../../rfcs/0038-knowledge-gossip-and-names.md) §6; provisory 2x vision range). |
| `AGGRESSION_TICKS` | `2_400` | Ticks an attack lets the two sides fight without crime: 2 minutes, renewed by each blow (ModernUO `Mobile.ExpireAggressorsDelay`). |
| `GUARD_CALL_TICKS` | `300` | Ticks guards can be called on someone after a crime in a guarded area: 15 seconds (ModernUO `GuardedRegion.GuardTimer`). |
| `GUARD_CALL_RANGE` | `14` | How far from the caller "guards" reaches, in tiles (ModernUO `CallGuards`). |
| `EVIDENCE_RANGE` | `4` | How far a witness must stand from a Guild Officer or Guard to present evidence, in tiles. |
| `GUARDS_KEYWORD` | `0x0007` | The speech keyword the client sends for "guards" (ModernUO `0x0007`). |

### `lib.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DEFAULT_AOI_RANGE` | `36` | Default Area-of-Interest tile radius (Chebyshev distance) for movement and removal broadcasts. Provisory 2x vision range paired with `dss-client`. |
| `ITEM_REACH` | `2` | How many tiles away a player reaches to lift an item or drop it (ModernUO's 2; ClassicUO lets the player try from 3 and shows the server's refusal). |
| `DEFAULT_SPEECH_RANGE` | `18` | Default speech hear radius (Chebyshev distance). |

### `litter.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LITTER_TICKS` | `72_000` | Ticks that what a player left on the ground lies there: an hour at 20 ticks a second, as in RunUO. It is enough to go to the bank and come back for the rest, and half of what the first floor stays open, whose end clears it anyway. |
| `MAX_DECAYS_PER_TICK` | `32` | Most items that go in one tick, with those in them. The rest go on the next ones, those due first before the others. A container that alone holds more goes by itself. |

### `live_map.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `REACH` | `6` | Blocks around its player's that a client is brought up to date with: 48 tiles or more each way, past what a client is shown of the world (provisory 2x vision range). |
| `SQUARE` | `5` | Blocks across the square one question is about. |
| `SIDE` | `8` | Tiles across a block. |
| `BLOCKS_PER_TICK` | `8` | Blocks one client is sent in a tick, two packets each. Most blocks of a wood or a cavern are some 400 bytes, so this is as much as a crowded view of items is given (`filling.rs`), and all a player can walk to in the next second follows within one. |

### `lodes.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `VEIN_GRAPHIC` | `0x1775` | A rock of the client's art, which its tile data lets anyone walk over. |
| `DRAWS` | `32` | How many tiles are drawn for one a vein can lie on. |
| `PATH_NODES` | `768` | Most tiles looked at for a walk from the middle of a chamber to its vein. |

### `login_guard.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MAX_CHECKS_RUNNING` | `4` | Password checks that may run off the loop at once, on the whole shard. |
| `MAX_FAILURES` | `5` | Wrong passwords an account, or an address, may send inside `FAILURE_WINDOW`. |
| `FAILURE_WINDOW` | `Duration::from_secs(10 * 60)` | How long wrong passwords are remembered, and how long a limited account or address waits. |
| `MAX_NEW_ACCOUNTS` | `3` | Accounts one address may create on first login inside `CREATION_WINDOW`. |
| `CREATION_WINDOW` | `Duration::from_secs(60 * 60)` | How long account creations by an address are remembered. |

### `metal_tiers.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WEAPON_WEAR_INTENSITY` | `20` | Kinetic stimulus intensity applied to a forged weapon with `MaterialProps` on each hit. |
| `ARMOR_WEAR_INTENSITY` | `25` | Kinetic stimulus intensity applied to the hit armor piece with `MaterialProps` on each hit. |

### `metrics.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `METRICS_SCHEMA` | `1` | Version of the `ShardMetrics` JSON. Bumped only when a field changes meaning; new fields are added with defaults, so an older reader still reads a newer snapshot. |
| `PUBLISH_EVERY_TICKS` | `20` | How often, in ticks, the loop publishes a snapshot (once a second at 20 Hz). |
| `EXACT_BELOW` | `32` | Values below this get a bucket each. |
| `SUB_BITS` | `4` | Sub-buckets per power of two above `EXACT_BELOW` (`2^SUB_BITS`), about 6 % resolution. |
| `SUB_BUCKETS` | `1 << SUB_BITS` |  |
| `FIRST_SPLIT_EXP` | `5` | `log2(EXACT_BELOW)`: the first power of two split into sub-buckets. |
| `BUCKETS` | `EXACT_BELOW as usize + (64 - FIRST_SPLIT_EXP as usize) * SUB_BUCKETS` |  |

### `miasma.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MIASMA_LIGHT` | `20` | The darkest the global light gets kept in the grey: a dusk at noon, darker than any night (`crate::sky::NIGHT_LIGHT`). |

### `minds.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WAKE_PROXIMITY_RANGE` | `12` | Tile radius around a move that wakes nearby `Notable`/`Prominent` minds. |
| `MAX_WAKE_SUBJECTS` | `4` | Maximum subject serials retained per wake reason summary. |
| `MAX_RECENT_FACTS` | `64` | Maximum recent fact summaries retained in the scheduler ring buffer. |
| `HOMEOSTASIS_PERIOD` | `10` | Cadence in ticks between protagonist homeostasis checks. |
| `AGGREGATE_REFRESH_PERIOD` | `25` | Cadence in ticks between collective aggregate recomputations. |
| `NOTABLE_RENOWN_THRESHOLD` | `80` | Renown threshold at which a `Common` mind is promoted to `Notable`. |
| `PROMINENT_CAST_MIN` | `3` | Minimum target `Prominent` mobile protagonist cast (`social-world.md` §2). |
| `PROMINENT_CAST_MAX` | `4` | Maximum target `Prominent` mobile protagonist cast (`social-world.md` §2). |

### `minds/thinkers.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `NEAR` | `4` | How near somebody comes for a thinker to have something to say to them, in tiles. |
| `ADDRESS_RANGE` | `8` | How far whom it speaks to may have gone meanwhile, in tiles. |
| `PATIENCE_TICKS` | `40` | How long an answer is waited for: two seconds. Later, whom it is about has walked on. |
| `GIVE_UP_TICKS` | `PATIENCE_TICKS as u64 + 5` | When the shard stops waiting for a broker that does not even say it has no answer. |
| `LEFT_ALONE_TICKS` | `12_000` | How long a thinker leaves alone whom it had something to say to: ten minutes. |
| `PAUSE_TICKS` | `100` | How long a thinker keeps quiet after it spoke, and whoever was spoken to is left alone by the others: five seconds. |
| `TOLD_TICKS` | `1_200` | How long whoever was spoken to feels it: a minute. The more did, the more a thinker holds its tongue. |
| `LONG_AWAY_TICKS` | `72_000` | How long somebody stays away to be met like new: an hour. |
| `SOON_TICKS` | `6_000` | How soon a portal opens or closes for that to be all there is to tell: five minutes. |
| `SETTLE_TICKS` | `200` | How often the shard looks who thinks: ten seconds. |
| `WINDOW_TICKS` | `24 * 60 * 60 * 20` | The ticks of a budget window: one real day, until the owner says otherwise ([RFC-0018](../../rfcs/0018-minds-off-the-tick.md)). |
| `DICE` | `0x0018_0002` | The salt of the dice utility picks with. |

### `minds/utility.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FULL` | `1_000` | The most a `Reason` or a worth can be. |
| `NEARLY` | `750` | What is worth at least this much of the best, in thousandths, may be done in its place. |

### `mounts.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `MOUNT_RANGE` | `1` | How near, in tiles, a rider must stand to mount. |

### `noise.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LOUDEST` | `16` | The furthest any step is heard, in tiles. |
| `LOAD_TILES` | `4` | The tiles a full load adds to a step; a lighter one adds its share. |
| `MUFFLED` | `500` | What something in the way leaves of a sound, per mille: a heap that shuts an opening, or whatever it is where no plan tells (`EcsrWorld::sound_round`). |
| `LEASH` | `16` | How far past its home range a creature goes after a sound, in tiles. |

### `npcs.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BANKER_RANGE` | `12` | How far a player may be from a banker to be heard, and to keep the bank box open (ModernUO `Banker.OnSpeech`, 12 tiles). |
| `HEALER_RANGE` | `4` | How near a ghost walks to a healer to be resurrected (ModernUO `BaseHealer.OnMovement`, 4 tiles). |
| `BANK_BOX` | `0x09AB` | The graphic of a bank box (ModernUO `BankBox`, `0x09AB`): it opens the gump `0x4A`. |

### `pace.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `WALK_TICKS` | `8` | Ticks a step takes walking on foot (400 ms), the slowest there is. |
| `RUN_TICKS` | `4` | Ticks a step takes running on foot, or on a mount that walks (200 ms). |
| `GALLOP_TICKS` | `2` | Ticks a step takes on a mount that runs (100 ms). |
| `HELD_STEPS` | `5` | The most steps a session holds, and so the most a client may have unanswered: ClassicUO asks for no more (`MAX_STEP_COUNT`). One step beyond them is refused. |
| `BURST` | `HELD_STEPS as u64 + 1` | The most steps taken at once, after the player stood or the line stalled. While the line stalls a client asks for the `HELD_STEPS` it may leave unanswered, and the first answer lets it ask for one more. Every later one has waited for its own pace since that answer. |
| `STEP` | `WALK_TICKS` | What one step costs. Credit is counted in parts of a step, so that every pace gets a whole number of them back in a tick. |

### `packs.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PACK_MAX_WEIGHT` | `1_600` | The most stones a pack animal's pack holds (ModernUO `StrongBackpack.MaxWeight`). |

### `party.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `CAPACITY` | `6` | Most members a party has, counting the players invited to it ([RFC-0030](../../rfcs/0030-secure-trade-and-parties.md) §3, the owner's). |
| `INVITE_TICKS` | `600` | Ticks an invitation waits for its answer: 30 s at 20 ticks a second (ModernUO `DeclineTimer`). |
| `MAX_TEXT` | `128` | Most characters of a party message (ModernUO `PartyMessage_PublicMessage`). |

### `pets.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FOLLOW_DISTANCE` | `1` | How near, in tiles, a pet stays to the one it follows. |
| `RUN_DISTANCE` | `4` | How far behind, in tiles, a pet runs to catch up. |
| `FOLLOW_RANGE` | `18` | How far, in tiles, a pet still sees the one it follows. |
| `ORDER_RANGE` | `14` | How far, in tiles, a pet hears its master's orders (ModernUO `RangePerception`). |
| `TRAVEL_RANGE` | `3` | How near its master, in tiles, a pet must stand to go with it through a portal, a rift or the floor's expulsion (ModernUO `BaseCreature.TeleportPets`, range 3). |
| `GUARD_RANGE` | `10` | How far, in tiles, a guarding pet sees who fights its master. |

### `plaza_file.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SCHEMA` | `1` | The one schema this code reads. |

### `poison.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DELAY` | `70` | Ticks from a poison taking to its first pulse: 3.5 s at 20 ticks a second. |
| `MESSAGE_INTERVAL` | `2` | Pulses between two times the victim feels the poison again. |
| `POISON_HUE` | `0x21` | Hue of what a poisoned mobile feels and shows (ModernUO `OnPoisoned`). |

### `portals.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ARRIVAL_SPREAD` | `8` | How far from the landing drawn for it a player arrives (`random_arrival`), in tiles. |
| `ARRIVAL_DRAWS` | `32` | How many tiles are tried for one the player can stand on. |
| `ARRIVAL_NODES` | `400` | Most tiles looked at for a walk from an arrival to the middle of it. |

### `rafdonia_structures.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ASM_EXT_STONE_WALL` | `1` | Assembly IDs matching `blueprints/projection.toml`. |
| `ASM_INT_TIMBER_PARTITION` | `2` |  |

### `recipes.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SCHEMA` | `1` | The one schema this code reads. |
| `MOST_SHOWN` | `10` | The most categories, and the most items of one, that a page of the menu shows. |

### `reference/guide.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STEPS` | `6` | How many levels, services and recoveries the tables go through before "e assim por diante". |

### `regen.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `HITS_PERIOD` | `220` | Ticks between two hits regained: 11 s at 20 ticks a second. |
| `STAM_PERIOD` | `140` | Ticks between two points of stamina regained: 7 s at 20 ticks a second. |
| `MANA_PERIOD_MAX` | `140` | Ticks between two points of mana regained with no Intelligence and no Meditation (7 s). |
| `MEDITATION` | `uo_types::skill_ids::MEDITACAO_FLUXO` | Catalog id of `meditacao_fluxo`, Meditation's stand-in ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `TICKS_PER_SECOND` | `20.0` | Simulation ticks in one second. |

### `repairs.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BLACKSMITH_RANGE` | `4` | How near the blacksmith a player must be, to ask and to hand the gear over. |

### `rift.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `OFFERING` | `200` | Magic stones the monument takes to open a rift. |
| `CITADEL_SPREAD` | `3` |  |
| `CITADEL_REACH` | `24` | How far from the citadel a player still counts as in it. |
| `MONUMENT_RANGE` | `3` | How near the monument an explorer must stand to offer. |
| `MONUMENT_GRAPHIC` | `0x1184` |  |

### `routines.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LOOK_TICKS` | `200` | How often the scheduler looks up: ten seconds. |
| `DAY` | `24 * 60` | Minutes in a day of the world. |
| `EASE` | `30` | How long before its hour, and after it, a shift still pulls, in minutes of the world. |
| `LATE` | `15` | How far off the clock somebody may be on a day, in minutes of the world. |
| `POST_WORTH` | `500` | What keeping one's post is worth when nobody waits there. |
| `RUSH_WORTH` | `1_100` | What it is worth while explorers come and go: more than anything else one is at. |
| `LEAD` | `1_200` | How long before a portal opens everybody goes to its post: a minute. |
| `SHIFT_WORTH` | `900` | What anything else is worth in its hour. |
| `AT_IT` | `100` | What whatever one is at already gains, so that nobody turns back halfway. |
| `WAITS` | `3` | How near somebody waits for whoever keeps a post, in tiles. |
| `HELD_TICKS` | `6_000` | How long whoever waits keeps somebody at its post: an hour of the world, five minutes. |
| `SNORES` | `6` | How often one who sleeps is seen to: a minute, in looks. |

### `rubble.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BOULDERS` | `[0x134F, 0x1350, 0x1351, 0x1352]` | Boulders as high as a body, which a client lets nobody walk over. |
| `WRECKAGE` | `[0x0C24, 0x0C25]` | Broken furniture, as high. |
| `BARS` | `[0x06F5]` | Its bars. |
| `WALL` | `[0x0080]` | Blocks of a stone wall. |
| `BLOW` | `300` | What a blow is worth, of `StimulusKind::Kinetic`: this much, and more for each point of strength. |
| `BLOW_PER_STRENGTH` | `4` |  |
| `BLOW_HEARD` | `12` | How far a blow is heard, in tiles: about as far as somebody running with a load. |

### `senses.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SHAPE_HUE` | `0x0001` | The colour of a shape: black, whatever it wears. |

### `session.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SUPPORTED_FEATURES_FLAGS` | `0x0003_801F` | Standard modern UO expansion bitmask sent in `0xB9` SupportedFeatures. |
| `CHARACTER_LIST_FLAGS` | `0x0000_0038` | Character list flags sent in `0xA9`: `0x10`, as many slots as the list shows; `0x08`, context menus (`context_menu.rs`), and `0x20`, tooltips (`tooltips.rs`), both of which the client asks for only when it is told of them. |
| `EMPTY_CLILOC` | `1_005_008` | A text the client has and that says nothing. For a number it does not have it shows an error. |
| `CHARACTER_SLOTS` | `5` | Character slots per account, as the `0xA9` list shows them ([RFC-0013](../../rfcs/0013-character-creation.md)). |
| `MAX_REFUSED_CHARACTER_REQUESTS` | `3` | Refused creations or deletions a connection may have before it is closed ([RFC-0013](../../rfcs/0013-character-creation.md) §5). |

### `sheets.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BACK` | `91` | The buttons that turn a table a page back and on, in any window. |
| `ON` | `93` |  |
| `BESTIARY` | `41` | The buttons of the explorer's sheet that answer as `[bestiary`, `[epitaphs` and `[tales` do. |
| `EPITAPHS` | `42` |  |
| `TALES` | `43` |  |
| `LINES` | `8` | Lines of a table on a page: a window with no more than the table fits on the smallest screen, 480 pixels tall. The explorer's sheet has more above it, and scrolls there once it is full. |

### `skills_catalog.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BPS_SCALE` | `10_000` | Fixed-point denominator for GURPS default factors and difficulty multipliers (`100%`). |
| `TRUNK_DEFAULT_BPS` | `4_000` | What a specialty takes from its trunk when its own `defaults` do not name the trunk, in basis points (`4_000` = 40%). Provisional, not yet the owner's number: the catalog's own trunk defaults run from 30% to 50%, and this is their median ([RFC-0046](../../rfcs/0046-original-skills-catalog.md) Phase B3). |
| `CATALOG_VERSION` | `1` | Supported catalog schema version. |

### `skills_ext.rs`

| Number | Value |
| --- | --- |
| `FNV_OFFSET_BASIS` | `0x811C_9DC5` |
| `FNV_PRIME` | `0x0100_0193` |

### `sky.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `DAY_LIGHT` | `0` | Light level of full day (ModernUO `LightCycle.DayLevel`). |
| `NIGHT_LIGHT` | `12` | Light level of deep night (ModernUO `LightCycle.NightLevel`). |
| `MAX_LIGHT` | `0x1F` | Darkest level the client draws. |
| `FULL_BRIGHTNESS` | `32` | What the client takes a global light from to weigh it against a personal one: it draws `max(personal, 32 - global)` thirty-seconds of full day. |
| `FLOOR_LIGHT_REACH` | `10` | How far, in tiles, the light one carries on the Labyrinth's floors reaches ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §7, front 10). |
| `FLOOR_PERSONAL_LIGHT` | `(FULL_BRIGHTNESS as u16 + FLOOR_LIGHT_REACH - DEFAULT_AOI_RANGE) as u8` | The personal light (`0x4E`) that reaches `FLOOR_LIGHT_REACH` tiles: in it one makes others out that far (`crate::senses::sharp_range`). |
| `FLOOR_TICKS_PER_UO_MINUTE` | `15` | Ticks in one UO minute on the Labyrinth's floors: 21,600 a day, which is eighteen minutes at 20 ticks a second ([RFC-0033](../../rfcs/0033-rafdonia-labyrinth-vertical-slice.md) §2.1). |
| `TICKS_PER_UO_MINUTE` | `100` | Ticks in one UO minute everywhere else: five seconds at 20 ticks a second (ModernUO `Clock.SecondsPerUOMinute`). |
| `LIGHT_CHECK_TICKS` | `100` | Ticks between two looks at the light of every player: five seconds, as ModernUO's `LightCycleTimer`. |
| `START_MINUTE` | `8 * 60` | The UO minute of tick 0 at `x = 0`: 8 AM, so a new world starts in daylight. |
| `MINUTES_PER_DAY` | `24 * 60` | UO minutes in a day. |

### `smelting.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SMELTING` | `uo_types::skill_ids::FUNDICAO_ACO` | Catalog id of `fundicao_aco`, the skill that smelts ore ([RFC-0046](../../rfcs/0046-original-skills-catalog.md); Mining smelted before). |
| `INGOT_GRAPHIC` | `0x1BF2` | Graphic of an iron ingot (ModernUO `BaseIngot`). |
| `FORGE_REACH` | `2` | How far, in tiles, the forge may be from the player (ModernUO's target range of 2). |

### `speech.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BREATH` | `10` | How many lines somebody says in one breath. Provisional (issue #427). |
| `BREATH_TICKS` | `10` | Ticks until somebody has breath for one more line: two a second. |

### `stables.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STABLEMASTER_RANGE` | `4` | How near a stablemaster a player must be, to ask and to hand the animal over. |
| `PET_RANGE` | `12` | How near the stablemaster the animal must be (ModernUO `StableTarget`, 12 tiles). |
| `RENAME_RANGE` | `12` | How near its master a pet must be to be named (ModernUO `RenameRequests`, 12 tiles). |
| `STABLE_FEE` | `2` | Magic stones for one animal, however long it stays. |

### `stacks.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GOLD_COINS` | `[0x0EED, 0x0EEE, 0x0EEF]` | The three gold coin graphics a client draws for one, a few and many coins. |
| `NO_SPOT` | `(0xFFFF, 0xFFFF)` | `(x, y)` of a `0x08` drop that names no spot: the item was dropped on a container's icon (a backpack on the paperdoll, a closed bag), not inside its open gump. |

### `stand_in.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PILES` | `[0x0EED, 0x0F10, 0x0E21]` | What stacks though it lies among the walls: gold, magic stones and bandages. |

### `state.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `AUTH_ID_TTL` | `Duration::from_secs(30)` | How long a relay `auth_id` handed out by `0xA0` may be used for the `0x91` game login. |

### `status.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `LABEL_MESSAGE` | `0x06` | `0xAE` message type of a name shown over an object. |
| `HIDDEN_HITS_MAX` | `25` | What another player's status bar counts hits out of (ModernUO `AttributeNormalizer`). |
| `FOLLOWERS_MAX` | `5` | Pet control slots a player has (ModernUO's default `FollowersMax`). |

### `structures.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `PORTAL_OPEN_SOUND` | `0x00EA` | Sound effects when a BIM-lite door or shutter swings open or shut. |
| `PORTAL_CLOSE_SOUND` | `0x00F1` |  |
| `BIM_AOI_ENTER_TILES` | `36` | AOI radius (in tiles from building footprint) at which a building enters a client's stream. |
| `BIM_AOI_LEAVE_TILES` | `BIM_AOI_ENTER_TILES + 8` | Hysteresis radius (in tiles) beyond which a streamed building is evicted (`StructureRemoved`). |

### `taming.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ANIMAL_TAMING` | `uo_types::skill_ids::DOMA_MONTARIAS` | Catalog id of `doma_montarias`, Animal Taming's stand-in ([RFC-0046](../../rfcs/0046-original-skills-catalog.md)). |
| `START_RANGE` | `2` | How near, in tiles, the creature must be when taming starts. |
| `KEEP_RANGE` | `6` | How near, in tiles, the creature must stay while it is tamed. |
| `ROUND_TICKS` | `60` | Ticks in a round of taming (3 s). |
| `MIN_ROUNDS` | `4` | Fewest rounds a taming takes. |
| `MAX_ROUNDS` | `7` | Most rounds a taming takes. |
| `MAX_FOLLOWERS` | `5` | Most pets one master leads (ModernUO `FollowersMax`, every animal here taking one slot). |
| `SPEECH_HUE` | `0x03B2` | Hue of the tamer's words to the animal (ModernUO `0x3B2`). |

### `targeting.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `TARGET_TIMEOUT_TICKS` | `600` | Ticks a target cursor waits for its answer: 30 s at 20 ticks a second (ModernUO's spell targets). |

### `taxes.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `ANNUAL_TAX` | `250` | Magic stones the Crown asks each residence year. |
| `YEAR_CYCLES` | `360` | Cycles entered that make a residence year. |
| `COLLECTOR_RANGE` | `4` | How near the collector an explorer must be. |

### `tester_box.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BOX_GRAPHIC` | `0x0E7D` | A wooden box, which opens the small chest gump. |
| `BAG_GRAPHIC` | `0x0E76` | A bag. |
| `GOLD_AMOUNT` | `1_000` | Gold in the box, for vendors, the bank and trades. |

### `testimony.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SAME_WORD_TICKS` | `5 * 60 * 20` | For how long somebody who says the same again only passes it on, and gives no new word: 5 min. |
| `CHANGE_OF_MIND_TICKS` | `10 * 20` | How long somebody's word stands before it may give the opposite one: 10 s. |

### `threat.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `GRUDGE_UNIT` | `100` | Grudges are kept in hundredths of a point, so that light blows count too. |

### `tooltips.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `KEPT` | `32` | How many of the tooltips a client asked for are looked at again. |

### `townsfolk.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `OUTING` | `24` | How far from its door somebody goes for a walk or for the evening, in tiles: what a path is found to. |

### `trade.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `FIRST_SERIAL` | `0x7E00_0000` | The serial of trade `0`'s first box; trade `i` has `FIRST_SERIAL + 2i` and the next one. |
| `BOXES` | `0x0100_0000` | How many trade boxes the range holds before the ids wrap around. |
| `BOX_GRAPHIC` | `0x1E5E` | Graphic of a trade box, sent on its player (ModernUO `SecureTradeContainer`). |
| `BOX_WIDTH` | `110` | Width of the area of the window where a player's offers lie (ClassicUO `TradingGump`). |
| `BOX_HEIGHT` | `80` | Height of that area. |
| `RANGE` | `2` | Tiles two players may stand apart to trade; farther, the trade is cancelled (ModernUO `NetState.ValidateAllTrades`). |

### `uses.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `USE_REACH` | `1` | How far, in tiles, an item on the ground may be from the player who uses it (ModernUO `Bandage.Range` before Age of Shadows). |
| `BANDAGE_SOUND` | `0x57` | Sound of a bandage that heals (ModernUO `0x57`). |
| `MESSAGE_HUE` | `0x03B2` | Hue of the shard's own messages to a player (the client's default system gray). |
| `STARTER_BANDAGES` | `50` | Bandages a character that starts with Healing finds in its pack (ModernUO `CharacterCreation`). |

### `vendors.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `VENDOR_RANGE` | `3` | How far a player may be from a vendor for it to hear "buy" (ModernUO `BaseVendor.HandlesOnSpeech`, 3 tiles). |
| `TRADE_RANGE` | `10` | How far a player may be from a vendor for an order to count (ModernUO `VendorBuyReply`, 10 tiles). |
| `MAX_DEPTH` | `32` | How deep the sell gump looks into a backpack's bags. |
| `RESTOCK_TICKS` | `20 * 60 * 60` | Ticks between restocks: an hour at 20 ticks a second (ModernUO `BaseVendor.RestockDelay`). |
| `MAX_WARES` | `250` | Most wares one vendor shows: `0x74` counts them in a byte, and each vendor has 256 serials, three of them for its shop containers. |
| `DISPLAY_SERIALS` | `0x7F00_0000` | First serial of the items the buy gump shows: the world allocates item serials upward from `0x40000000` and never reaches here. Vendor `n` of the config owns the 256 serials from `DISPLAY_SERIALS + n * 0x100`. |
| `SHOP_PACK` | `0x0E75` | The shop containers' graphic: a backpack, which ClassicUO reads in reverse order. |
| `BUY_GUMP` | `0x30` | The buy gump (`0x24`). |

### `wake_sleep.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `SLEEP_IDLE_TICKS` | `10` | Consecutive quiet ticks before a woken building returns to sleep. |
| `FIRE_WARNING_COOLDOWN_TICKS` | `60` | Cooldown between repeated fire/smoke warning messages to the same occupant (3 s at 20 TPS). |

### `weather.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `STAGE_TICKS` | `600` | Ticks a storm stays on one stage: thirty seconds at 20 ticks a second (ModernUO's weather timer). |
| `STAGES` | `30` | Stages in a storm's cycle (ModernUO `m_Stage %= 30`). |
| `NO_WEATHER` | `0xFE` | The kind `0x65` sends for a storm with no drops yet: the client draws nothing. |
| `STOP_WEATHER` | `0xFF` | The kind that tells the client to stop its weather. |
| `STORMS` | `15` | How many storms drift (ModernUO's fifteen `AddDynamicWeather`). |
| `STORM_SIZE` | `400` | A storm's side, in tiles. |
| `STORM_SPEED` | `8` | Tiles a storm drifts each stage. |
| `STORM_BOUNDS` | `(5120, 4096)` | The storms stay within `(0, 0)` to here. |
| `STORM_TEMPERATURE` | `15` |  |
| `STORM_CHANCE_OF_SNOW` | `5` | How many cycles in a hundred turn the temperature over: rain becomes snow. |

### `weight.rs`

| Number | Value | What it is |
| --- | --- | --- |
| `BODY_WEIGHT` | `14` | What a body weighs on its own, in stones (ModernUO `Mobile.BodyWeight`). |
| `OVERLOAD_ALLOWANCE` | `4` | Stones over the maximum that still walk freely (ModernUO `WeightOverloading`). |
| `BACKPACK_MAX_WEIGHT` | `550` | The most a backpack holds, in stones, not counting itself (ModernUO `Backpack.MaxWeight`). |
| `MAX_DEPTH` | `32` | How deep `carried` looks into containers inside containers. |
