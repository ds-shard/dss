# RFC-0021: Items on the Ground

- **Status:** Accepted (2026-12-14)
- **Amended by:** [RFC-0036](0036-clients-served.md) §1 (the shard serves clients from 7.0.18, so ground items are always a 26-byte `0xF3`)
- **Owner:** `uo-ecsr` (shared item types, `Amount`, `DefinePrefab`, `DefineItemType`, `SpawnItem`, `Litter`, `LitterCmd`), `uo-world` (placements, showing items to players, decay), `uo-protocol` (World Item `0x1A` / `0xF3`), `uo-db` (storage, `OpKind` 9, `CommandKind` 110 and 111, `LitterKind` 400 and 401), `uo-server` (`[[item_types]]`, `[[items]]`)
- **Depends on:** RFC-0001 (prefabs as `IsA`), RFC-0008 (op-log, command replay), RFC-0014 (what is in view), RFC-0019 (spawn rules as commands)

## Context

Until now the only items in the world were the clothes a character wears. The spatial grid already indexed items lying on the ground and `items_in_range` could list them, but nothing put one there and no client was ever told about one. Items on the ground (UO's "world items") come before everything that moves items around: picking up, dropping, containers, loot and crafting all start or end with an item lying somewhere.

An item type is the other half. A shard has thousands of gold piles and only one idea of what gold looks like. RFC-0001 planned prefabs as `(IsA, prefab)` with instances "inheriting" base components, but Flecs v4 copies a prefab's components into each instance by default (`OnInstantiate` is `Override`): an instance owns its copy and a later change to the prefab does not reach it.

## Decision

### 1. Item types are shared prefabs

`Name`, `Body`, `Hue` and `Weight` carry the Flecs trait `(OnInstantiate, Inherit)`. An instance of a prefab reads them from the prefab (`has` is true, `owns` is false) until it sets its own, which then shadows the prefab's for that instance only. Redefining a type changes every item of it that has not set its own value, with no fact per item. Snapshots keep only what an instance owns (as before), so a shared value lives once, on the prefab.

The same trait applies to the `Human` prefab: players share its body, hue and name until they set their own. Stats, vitals, skills and the other components keep the default and stay copied, since each mobile changes them for itself.

### 2. What an item owns

A ground item is a prefab instance that owns `Position`, `InFacet` and, when they differ from its type's, `Amount` and `Hue`. `Amount(u16)` is the size of a stack; it is absent when the stack is one unit, and zero is refused. An item on the ground has no `EquipSlot` and is not `HeldBy` anyone; `sync_grid` puts it in its tile's cell, and `ground_item(serial)` reads it only while the grid has it there.

### 3. Defining a type is a fact and a command

`Fact::DefinePrefab { name, components }` (`OpKind` 9) sets the components a prefab owns to exactly that list, sorted by kind, creating the prefab if it is missing and removing any owned kind left out. A name is 1 to 64 ASCII letters, digits or underscores, starting with a letter; a list with a repeated kind or an instance-only kind (`Position`, `EquipSlot`, `LiftOrigin`, `PlayerCharacter`, `Amount`) is refused before anything changes. Restoring a snapshot gives each prefab exactly the components it owned when saved, so a seeded prefab that was redefined does not get back what `EcsrWorld::new()` seeds it with. The fact is logged only when the definition changes, so a shard that boots with the same types logs nothing.

`GameCommand::DefineItemType { item_type, name, graphic, hue, weight }` (`CommandKind` 110) defines an item type from those four values. An item type owns nothing but an item's look, so a prefab that owns more, like the `Human` players spawn from, can never be redefined as one, and `SpawnItem` refuses it (`NotAnItemType`); `GameCommand::SpawnItem { item_type, facet, at, amount, hue }` (`CommandKind` 111) puts one item of a defined type on tile `at`, Z included. Neither has an actor. Like `SpawnCreature`, the placer settles Z from terrain before it makes the command, so a replay puts the item in the same place whatever terrain the replaying build has.

### 4. Placements

`ShardConfig::item_types` lists `ItemType { item_type, name, graphic, hue, weight }` and `ShardConfig::items` lists `ItemPlacement { item_type, facet, at, amount, hue }` (`[[item_types]]` and `[[items]]` in `uo-server.toml`; both empty by default). A table that names a magic stone, an essence, a metal's ore, ingot or gear, what bars a tunnel, a wall of the city or a prefab every world is born with that is more than a look is refused: the shard defines those itself, with a grade, a colour or a matter that a table has no way to give. On the first tick after boot and then every `SPAWN_PERIOD` (200 ticks, 10 s), the shard first defines every listed type the world lacks or defines differently, then places an item for every placement whose tile has no item of that type lying on it. At most `MAX_PLACEMENTS_PER_TICK` (32) items appear in one tick; the rest come on the next tick. With terrain, Z is snapped to the tile's top surface, and a placement on a tile with no place to stand logs a warning and places nothing. Types the configuration stops listing stay in the world, since items may still be instances of them. The types and essences the shard defines itself follow its data the same way, once as it boots (`follow_the_content`, RFC-0055 decision 5): those a saved world has and defines differently are defined again, unless the configuration lists them, and one the configuration stops listing is the shard's again. When the most a matter can lose changes, each piece keeps the points it had lost; one that had lost as much as it can lose now, or more, is left a point from breaking, and one already broken stays at 0.

### 5. Players see them

A player entering the world is sent a World Item for each ground item in view, after the mobiles in view, and a new item is sent to every player who has its tile in view. A step that changes the player's view sends the items that came into view and a `0x1D` for those that left it. The packet follows the client's version: `0x1A` before 7.0.0.0, `0xF3` from it (24 bytes, or 26 from 7.0.9.0). A legacy `0x1A` reads graphics from `0x4000` up as multis, so a legacy client is not sent an item with such a graphic.

> Amended by [RFC-0036](0036-clients-served.md) §1: the shard serves clients from 7.0.18 only, so every ground item goes as a 26-byte `0xF3` and no graphic is held back. `uo-protocol` still encodes `0x1A` and the 24-byte `0xF3`.

> Amended for issue #291: nothing limits how many items lie in one place, but a connection's queue holds a limited number of packets and a client with more waiting is cut (#272). A client is therefore sent at most `ITEMS_PER_TICK` (128) items a tick, nearest first, and the rest on the next ticks, each as it is when it is sent. The `0x1D`s of items left behind count too, and get half of a tick while both wait. An item that leaves the ground before it was sent is not mentioned, unless it had only just appeared: then its `0x1D` still goes, and the client ignores it. On a change of facet no `0x1D` is sent for the ground left behind: the client forgets it with the map.

### 6. What players leave there goes

Added for issue #578. An item that a player leaves on the ground goes after `LITTER_TICKS` (72,000 ticks, one hour, as in RunUO), with everything in it, and whoever has it in view is sent a `0x1D`. An hour is enough to go to the bank and come back for the rest. The clock is the tick, so the time the shard is down does not count.

**What has a time.** The component `Litter { until_tick }`, which only `GameCommand::Litter(LitterCmd::Leave { item, until_tick })` gives (code 400). The shard issues it right after a player's own act left the item there: a drop, a throw, or a craft whose product lands at the feet because the backpack is full. What was on a player's cursor and lands at its feet, because the place it was lifted from is gone, gets its time by the next tick, whether the drop was refused or the player logged out or died. It is a command of its own, not an effect of `DropItem`, so logs written before it still replay to the same facts. What the shard or its operator placed has no `Litter` and never goes, and neither does what already lay on the ground when this was added: nothing tells a player's sword from a placed one there. It gets a time once a player picks it up and drops it.

**How the time goes on.**

- Lifted and dropped again, an item starts anew. Put in a container or worn, it has no time. On a cursor it keeps the one it had, and does not go: a drop that is refused puts it back with it.
- Adding to a pile or a container that has a time starts that time again. One the shard placed stays without one, whatever is put in it.
- The rest of a pile has the time of the pile.
- What falls out of a container that burns or breaks on the ground has the time the container had left, or none if it had none. What falls out of one that burns up on a player lands at its feet, and starts anew. When a player's throw breaks it, its contents start anew, as thrown.
- A thing thrown or knocked about by anyone but a player keeps the time it had, or none.
- A corpse keeps its own clock (RFC-0023), and so does an essence (RFC-0033 §3.1); if an essence has both, the first one up takes it.
- It is the same under a roof as outside. No player owns a house here: what must last goes in the bank.

**What is kept for good.** A document or its seal, a chronicle, a fragment stone, what backs a claim or is claimed, what issued a document, and what is entangled with something else (`EcsrWorld::keeps_for_good`): each is evidence (RFC-0033 §3.2), or another entity depends on it. A container that holds one stays too, with all that is in it. When its time is up, the shard gives it another `Leave` instead, and so looks at it once an hour. One that nobody can lift any more, because its type was made fixed, cannot have another: it is passed over for as long as it is both.

**When.** `EcsrWorld` keeps what has a `Litter` in the order it is due, by observers, as it keeps the spatial grid; nothing scans the items, and a tick with nothing due looks at one entry. Each tick issues `LitterCmd::Decay { item }` (code 401) for at most `MAX_DECAYS_PER_TICK` (32) items, counting what is in them; the rest go on the next ticks, those due first before the others. A container that alone holds more goes by itself.

## Invariants

1. Types and ground items appear only through `DefineItemType` and `SpawnItem` commands applied by `apply_command`; the placer never touches the world.
2. Command replay re-runs them like any other command and reaches the same world (`replay::tests::item_types_and_ground_items_come_back_in_a_replay`).
3. A shared value is stored once, on its prefab; an instance's snapshot holds only what it set for itself (`ground_items_share_their_type_until_they_set_their_own`).
4. A refused definition or placement changes nothing and logs no fact (`a_bad_item_type_or_ground_item_changes_nothing`).
5. A prefab restored from a snapshot owns exactly what it owned when saved (`a_redefined_seeded_prefab_keeps_its_definition_through_a_snapshot`).
6. Only an item with a `Litter` decays, by a `Decay` command and never before its tick, which a restart does not move (`what_a_player_drops_goes_on_its_tick`, `a_restart_does_not_start_the_time_again`).

## Alternatives rejected

- **Copying a type's components into every item (the Flecs default).** A thousand gold piles would store a thousand names and graphics, every save would carry them, and changing what gold looks like would mean a fact per pile.
- **An `ItemKind` enum or a type table outside the world.** It goes against RFC-0001's relations over enums, and the op-log could not say when a type changed.
- **Placing items straight from the config at boot, without commands.** The facts would have no cause, and a replay could not re-create them.

## Follow-ups

- Picking up and dropping (`0x07`, `0x08`, `HeldBy`); a placement then decides whether it refills a tile a player emptied or is a one-off.
- Containers (`ContainedIn`) and what they hold.
- Item types and placements stored in the world (placed by staff in game) instead of the config file.
- Telling players who see an item when its type changes while they look at it (today a redefinition reaches them on their next view).
