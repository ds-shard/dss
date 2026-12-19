# Ideas Not Yet Designed

- **Status:** Living list. Each entry is an owner's idea, noted so it is not lost. It is not settled design; when the owner takes one up, it moves into a design document or an RFC and leaves this list.

Each entry says what the owner asked for, what it could mean, and what it touches. Where the classic client limits it, the entry says so: what the server controls (what it sends, the rules) can come early; what only the client draws needs the shard client ([RFC-0017](../rfcs/0017-shard-client.md)) or server-driven gumps ([RFC-0010](../rfcs/0010-server-driven-ui-and-client-fork.md)).

## Paperdolls for monsters

*Noted 2026-12-19.*

Double-clicking a creature opens a paperdoll of its body and of what it wears and carries: a goblin in a stolen helmet with a looted sword, a troll's club. Monsters already wear items through `EquippedOn` (pillar B1, material physics), so what they wear is real and can be looted, broken or stolen.

- **Client limit:** the classic client draws paperdolls only for human bodies (`0x88`, RFC-0016 §3). It needs a server-driven gump or the shard client, with art per body.
- **Touches:** RFC-0010, RFC-0016, RFC-0017, RFC-0035 (descriptors read the same worn items).

## Items are the interface

*Noted 2026-12-19.*

Game and interface features come from items and skills, not from the client for free. What you carry and what you know decide what you can see.

- **Containers differ.** A backpack, a satchel and a mule's packs differ in the weight they carry, the number of items they hold and maybe their volume. Each is a property of the container, not a global rule, and comes from its material (pillar B1).
- **The minimap needs a map.** The minimap shows a region only while you carry a map of that region. Maps are items made by Cartography (see below), and they can be incomplete or wrong.
- **North needs a compass, indoors.** Outdoors the sun and the stars may tell north by the time of day; inside a dungeon you need a compass. Other instruments fit the same idea: a clock or an hourglass for the time, a sextant for coordinates.
- **Skills reveal state.** Skills decide how much a player reads about:
  - **the world:** weather to come, the age of tracks, the quality of an item;
  - **social life:** opinions, who is linked to whom, and recognizing a covered profile without a signature (RFC-0035);
  - **oneself:** with Anatomy your hits are a number, without it a word (`ferido`, `à beira da morte`).
- **What the server can do now:** container limits (weight and item count are server rules, RFC-0025), and holding back information it sends (vaguer status, fewer details in names and tooltips).
- **Client limit:** the classic client always draws its own minimap and the exact numbers it receives. Gating the minimap by a map item, or replacing numbers by words in the client's own gumps, needs the shard client.
- **Touches:** RFC-0010, RFC-0015, RFC-0016, RFC-0017, RFC-0025, RFC-0035.

## Fog of war

*Noted 2026-12-19.*

Two layers:

- **Perception:** the server sends only what the character perceives: line of sight (`uo-data` 3D LOS), light and darkness (day and night), stealth, and skills that widen or sharpen sight. What is never sent cannot be shown by a modified client, so this is also anti-cheat. It refines the AOI of RFC-0014 from a radius into perception per viewer. Per-viewer LOS has a cost that RFC-0022's `town` scenario must measure.
- **Memory:** the world map and the minimap show only explored land. Exploring is remembered per character, and a map item carries the explored area of whoever drew it, so maps are how memory is shared and sold.
- **Client limit:** perception is server-side and can come early. Explored-area memory on the minimap needs the shard client.
- **Touches:** RFC-0009 (terrain cells), RFC-0014, RFC-0017, RFC-0024 (light), Cartography below.

## A large web of skills (150+)

*Noted 2026-12-19.*

Many more skills than classic UO's 58, which relate to each other in a web, not a tree (pillar A2).

- **Skills are data.** Each skill is a definition entity, and its relations to other skills are pairs:
  - `(EasesLearning, other)` with a factor: a martial master gains a new weapon skill faster;
  - `(AdvancedOf, base)`: an advanced skill that requires its base, and may replace it;
  - `(CombinesInto, result)`: two skills that merge into one past a level.
- **Attributes can be skills.** Some are trainable and some are not; something in the world can unlock one. A player with the essence of the Demonic Eye could train Vision, which then feeds perception (fog of war, above). Essences are things in the world (items, marks, relations), not a menu choice.
- **Cartography:** drawing a map of the land you explored, copying a map, joining maps, and maybe forging false ones. Maps are the item that turns on the minimap for their region (above). They can be traded, stolen and wrong, like knowledge in RFC-0035.
- **Caps need rethinking.** RFC-0015's 700.0 total cap was made for 58 skills. With 150+, the cap and the gain odds must be redesigned, likely together with the web (eased learning, merging).
- **Client limit:** the classic client shows only the 58 skills of `skills.mul`. RFC-0017 already plans skill ids up to 255, with names, groups and icons from a shard patch (capability `skills_ext`). Until then, extra skills can live in a server-driven gump (RFC-0010).
- **Touches:** RFC-0015, RFC-0017 (§ skills, capability bit 3), RFC-0010, RFC-0035.
