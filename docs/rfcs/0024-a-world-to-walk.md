# RFC-0024: A World to Walk

- **Status:** Accepted (2026-12-19; proposed 2026-12-17)
- **Amended by:** [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1, §2 and §7 (Rafdonia and the labyrinth floors replace Felucca and Trammel; the labyrinth's clock and light; the Blue, Red and descent portals). What was Britannia's is gone from the code: §1, §4, §5 and §6, and the music and fixed fronts of §3; [RFC-0067](0067-one-language-for-places.md) Emenda 5 (rain and snow put out fires in the open: §3 and invariant 1)
- **Owner:** `uo-world` (the sky planner, the weather, the `Teleport` command), `uo-db` (its op-log code, 210), `uo-protocol` (`0x4F`, `0x4E`, `0xBC`, `0x6D`, `0x65`, `0xB1`), `uo-server` (`season`, `light`, `weather`)
- **Depends on:** RFC-0008 (the tick is the clock; planners are never saved), RFC-0014 (what is in view), RFC-0021 (items on the ground)
- **Front:** 10 of [Basic UO Parity](../design/basic-uo-parity.md)

## Context

Walking around the shard shows a world that never changes: always noon, no music, no rain, doorways with no doors and dungeon entrances that lead nowhere. ClassicUO already draws all of it from classic packets; what is missing is the server side that decides the hour, the region, the weather and the decoration.

The front lands in small parts, one per theme. This RFC grows with them.

## Decision

### 1. Regions are read-only data

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1: the world leaves Britannia for Rafdonia (2400×2400, a walled core of districts) and the labyrinth floors. The owner decided on 2026-12-25 that the classic maps are not played ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1): `regions.rs` and its table are gone, and with them the dungeon's fixed darkness of §2. Rafdonia's own districts need regions of their own when a rule asks for them.

`regions.rs` holds the towns and dungeons of Britannia: ModernUO's `regions.json`, its Felucca `TownRegion`s and `DungeonRegion`s (and the fields and districts whose parent is neither), each with a name, a kind, its `0x6D` music and its rectangles. Trammel has the same map and uses the same table; the other facets have none yet. A region is not world state: it is compiled in, never saved, and no command changes it. Lookup is a scan of about a hundred rectangles, made only by planners that run every few seconds.

Rejected: regions as entities with `(InRegion, region)` pairs. Nothing changes a region while the shard runs, and a relation per tile or per mobile would be state to save and replay for no gain. When regions become editable (housing, guards set by players) they move into the world.

### 2. The clock, light and season

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2 and §7 (front 10): Rafdonia keeps two real hours a day, but on the labyrinth floors a day lasts 18 real minutes and light reaches 10 tiles.

The world's clock is its tick. A UO minute is 100 ticks (5 s at 20 ticks a second), so a UO day lasts two real hours, as ModernUO's `Clock`. Tick 0 is 8 AM at `x = 0`; each facet is 320 minutes ahead of the one before it, and every 16 columns east are a minute later. The clock is never saved on its own: it follows the tick the world is restored at.

The global light (`0x4F`) is ModernUO's `LightCycle`: night (12) until 4 AM, brightening to day (0) by 6 AM, day until 10 PM, then darkening to night by midnight. Inside a dungeon region it is 26 at every hour. `ShardConfig::sky.fixed_light` (`light` in `uo-server.toml`) keeps one level everywhere instead, as ModernUO's `[GlobalLight` does for a staff member who has to see the night now.

A player entering the world gets `0xBC` (the season, with its sound) right after the map, then, after what it wears, its personal light `0x4E` (0, but on the labyrinth floors) and its global light. Every 100 ticks the sky planner looks at each player in the world and sends `0x4F` only when its level changed; `SessionState::light` remembers the last level sent, and is cleared when a character enters the world.

On the labyrinth floors a UO minute is 15 ticks, so the day of 21,600 ticks lasts 18 real minutes, with the same hours as anywhere. By day one sees there as far as on the island. The night has no light of its own (global light 31), and the light everyone carries, a personal light of 6, reaches 10 tiles: the client draws the brighter of the two (`max(personal, 32 - global)`), and the shard lets one make others out by that same light ([RFC-0041](0041-embodied-senses-scale-and-physical-verbs.md) §2). A portal changes both at once, before anybody is shown.

The season is the same on every facet, `ShardConfig::sky.season` (`season`), summer by default. Rejected: seasons that turn with the clock. The client's winter and desolation art change how the land reads, so a season is a choice for the shard, not something that happens to a player in the middle of a hunt.

### 3. Music and weather

> The owner decided on 2026-12-25 that the classic maps are not played ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1): no region plays music, and the fixed fronts and Trammel's storms are gone. The fifteen storms drift over the island alone (`weather.rs`).

A region's music (`0x6D`) reaches a player as it enters the world and whenever an accepted step takes it into a region whose music differs from the last tune its client got (ModernUO `Region.OnRegionChange`). `SessionState::music` remembers that tune. Stepping out of a region with music into the open land sends nothing and forgets the tune, so the client lets it play out and the next town starts its own; walking back into the same town plays it again, as on ModernUO.

The weather (`0x65`) is ModernUO's `Weather`: three fixed fronts (the ice island, snow at -15; around the entrances of Covetous and Despise, rain at +15 half the time) and fifteen 400 by 400 storms on each of Felucca and Trammel that drift 8 tiles a stage. A front runs a cycle of 30 stages of 600 ticks (30 s): when a cycle starts it brings weather or not, and 5% of the time its temperature turns over (rain becomes snow); a front that brings weather thickens by 5 drops a stage for fifteen stages, then thins to 10. Where ModernUO rolls dice, a front hashes its facet, its index and the cycle, so the weather is a function of the tick, like the light. A storm is placed anywhere in bounds when its cycle starts and drifts on a heading from sixteen points of the compass, turning when it would leave the map; storms may overlap, and where fronts overlap the first in order wins. Dungeons are dry.

Under a roof there is no weather either (issue #693), by the rule that shelters a fire (RFC-0067, Emenda 5): a player who goes into a house is told to stop the rain, and is sent it again outside. Its client is told once it has been there for a second, so pacing in a doorway tells it nothing, because the client announces the rain each time it begins.

Every 600 ticks the weather planner sends each player the weather it stands under, as ModernUO's fronts do each stage; a client draws it only when the kind changes. A player that walked out from under a front is sent `0xFF`, which stops its client's weather at once instead of letting it run out. `ShardConfig::sky.weather` (`weather = false`) keeps the sky dry.

> Amended by [RFC-0067](0067-one-language-for-places.md), Emenda 5: one rule of the game now reads the weather, the rain on fires in the open, and what the rain does to them is a logged command. The weather itself is still neither saved nor logged.

Rejected: weather as world state with a planner that rolls dice each stage. It would have to be saved or logged to replay the same rain, and no rule of the game reads the weather.

### 4. Doors

> The owner decided on 2026-12-25 that the classic maps are not played ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1): `doors.rs` and its table are gone. The island's doors, when it has some, will be world items with a door component, as the last paragraph here foresees, so that a replay knows which stand open.

`doors.rs` holds every door and gate of ModernUO's decoration (`Distribution/Data/Decoration`, its `Britannia`, `Felucca` and `Trammel` folders): about 650 on each of Felucca and Trammel, one row per facet, with the closed graphic, the facing, the sound and the other half of a double door (ModernUO's `Decorate` links a door to one of its type at its height within a tile). Like the regions, the table is compiled in and read-only.

A door reaches a client with the ground items in view, as a `0x1A`/`0xF3` World Item that no one can lift, with the serial `0x7FFF_0000` plus its row (the world allocates its own item serials from `0x4000_0000` and would reach that range only after a billion items). A double-click from within two tiles opens it, and its other half, or closes it (ModernUO `BaseDoor.Use`): the graphic becomes the next one, the door moves by its facing's offset, and the players near it get the new `0x1A` and the `0x54` sound. A door does not close while a mobile stands where it closes to. Every 200 ticks the shard closes the doors that have been open for 400 ticks (20 s) and are not in the way.

Which doors stand open is kept in `ShardState`, not in the world: it is not saved or logged, and every door is closed when the shard starts. Nothing in the world reads it, since the server does not check a step against items yet; the client already refuses to walk into a closed door. Rejected: doors as world items with a door component and `OpenDoor`/`CloseDoor` commands. That is where doors go once something in the game depends on them (locks and keys, houses, a step blocked by a closed door), and the table here becomes the placements that create them.

### 5. Teleporters

> The owner decided on 2026-12-25 that the classic maps are not played ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1): `teleporters.rs` and its table are gone. The `Teleport` command stays: portals use it.

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1: Britannia's dungeons, and so these teleporters, give way to the labyrinth floors and their descent portals.

`teleporters.rs` holds the teleporters of ModernUO's `Distribution/Data/teleporters.json` on Felucca and Trammel, as its `[TelGen` places them: the stairs, ladders and holes of the dungeons and their entrances, about 900 tiles, each a source tile with its height and a destination on the same facet (an entry marked `back` adds the way back; a later entry replaces an earlier one on its tile within 12 Z, as `GenTeleporter` deletes those). Moongates, which ask where to go, are not here: they need a gump and come in their own part. The table is compiled in and read-only, and a teleporter is not an item and never reaches a client.

After each accepted step of a player, the shard looks for a teleporter on the tile it reached, from its height up to 14 above it, as ModernUO's `Mobile.Move` hands a mobile to an item at its Z or less than 15 above. Where it finds one it applies `GameCommand::Teleport { mobile, facet, to }`, a logged command (op-log code 210) that moves the mobile with `set_mobile_position`, so a replay puts it where the shard did. The client is told where it now stands with `0x20` (after `0xBF` 8 when the facet changes), which also restarts the step sequence at 0 on both sides; the players around the old and the new place see it leave and arrive as after any step, and its light, music and weather are sent if they changed. Only a player's step looks for a teleporter: creatures keep to their side, as ModernUO's teleporters do by default, and arriving on a teleporter takes nothing, so a destination next to a way back does not bounce.

Rejected: teleporters as world items with a destination component. As with the doors, they become items when something can change them (a gate a player opens, a moongate cast by a spell).

### 6. Public moongates

> Amended by [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §2 and §7 (front 10): travel is through the Blue and Red portals of the Praça Dimensional, which open on a cycle, not through moongates. The owner decided on 2026-12-25 that the classic maps are not played ([RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §1): `moongates.rs`, its list and its refusals are gone.

`moongates.rs` holds ModernUO's `PMList.Trammel` and `PMList.Felucca`: nine gates on each facet, by Moonglow, Britain, Jhelom, Yew, Minoc, Trinsic, Skara Brae and Magincia, and New Haven on Trammel or Buccaneer's Den on Felucca. (ModernUO places Magincia at the map's average Z; the table puts it at 31, where that lands on the classic map.) A gate reaches a client like a door, as a World Item with graphic `0xF6C` that no one can lift, with the serial `0x7FFE_FF00` plus `100 × list + entry`, below the doors.

Stepping into a gate (at its Z or up to 14 below it, as for a teleporter) or double-clicking one from the next tile opens its list: a `0xDD` gump laid out as ModernUO's `MoongateGump`, a tab per facet with the player's own facet's page open, a radio per destination and OKAY and CANCEL, with the gate's sound `0x20E`. `SessionState::moongate` remembers the gate. A radio's switch id is `100 × list + entry`, so the answer, `0xB1`, names a destination whatever page it was on. OKAY with a destination moves the player there with the logged `Teleport` of §5 and plays `0x1FE` at the far gate, if it still stands within a tile of the gate it opened the list at ("You are too far away to use the gate.") and is not already by the destination ("You are already there."). An answer to a list the session was not sent, a second answer, CANCEL or OKAY with nothing picked does nothing.

A criminal, or a player that struck a person or was struck by one in the last 30 seconds (ModernUO `SpellHelper.CheckCombat`, kept from RFC-0027's aggressions), gets no list ("Thou'rt a criminal and cannot escape so easily.", "Wouldst thou flee during the heat of battle??"), and the same is checked again on the answer. A murderer's list has only Felucca's tab (ModernUO `PMList.RedLists`), and an answer naming a Trammel gate is refused ("You are not allowed to travel there."). Arriving through a gate or a teleporter closes a bank box left far behind and warns a murderer that walks into a guarded town, as a step does.

Not yet: ModernUO also refuses a player that is casting; that waits for spells (front 9). Nothing travels with the player yet: a pet whose master goes through a gate or a teleporter stays behind and waits, as a pet does for a target that is elsewhere or far away ([RFC-0032](0032-taming-pets-and-mounts.md) §1).

## Invariants

> Invariant 1 is amended by [RFC-0067](0067-one-language-for-places.md), Emenda 5: rain and snow wet fires in the open, by a logged command. That is the only way in which the sky changes the world.

1. The sky never changes the world: light, season and weather are computed from the tick, the configuration and a mobile's position, and nothing about them is saved or logged.
2. A client is sent `0x4F` only when its level differs from the last one it got.
3. Rain and snow fall on the island only, never on a floor of the Labyrinth.
4. *(Went with the doors of §4.)*
5. A place moves a mobile only through the logged `Teleport` command.
6. *(Went with the moongates of §6.)*
