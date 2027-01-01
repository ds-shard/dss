# Ideas Not Yet Designed

- **Status:** Living list. Each entry is an owner's idea, noted so it is not lost. It is not settled design; when the owner takes one up, it moves into a design document or an RFC and leaves this list.

Each entry says what the owner asked for, what it could mean, and what it touches. The vanilla client's limits do not constrain these ideas: the shard has its own client ([RFC-0017](../rfcs/0017-shard-client.md)), and whatever it must draw is built there.

## Paperdolls for monsters

*Noted 2026-12-19.*

Double-clicking a creature opens a paperdoll of its body and of what it wears and carries: a goblin in a stolen helmet with a looted sword, a troll's club. Monsters already wear items through `EquippedOn` (pillar B1, material physics), so what they wear is real and can be looted, broken or stolen.

- **Touches:** RFC-0010, RFC-0016, RFC-0017, RFC-0038 (descriptors read the same worn items).

## Items are the interface

*Noted 2026-12-19.*

Game and interface features come from items and skills, not from the client for free. What you carry and what you know decide what you can see.

- **Containers differ.** A backpack, a satchel and a mule's packs differ in the weight they carry, the number of items they hold and maybe their volume. Each is a property of the container, not a global rule, and comes from its material (pillar B1).
- **The minimap needs a map.** The minimap shows a region only while you carry a map of that region. Maps are items made by Cartography (see below), and they can be incomplete or wrong.
- **North needs a compass, indoors.** Outdoors the sun and the stars may tell north by the time of day; inside a dungeon you need a compass. Other instruments fit the same idea: a clock or an hourglass for the time, a sextant for coordinates.
- **Skills reveal state.** Skills decide how much a player reads about:
  - **the world:** weather to come, the age of tracks, the quality of an item;
  - **social life:** opinions, who is linked to whom, and recognizing a covered profile without a signature (RFC-0038);
  - **oneself:** with Anatomy your hits are a number, without it a word (`ferido`, `à beira da morte`).
- **Touches:** RFC-0010, RFC-0015, RFC-0016, RFC-0017, RFC-0025, RFC-0038.

## Fog of war

*Noted 2026-12-19.*

Two layers:

- **Perception:** the server sends only what the character perceives: line of sight (`uo-data` 3D LOS), light and darkness (day and night), stealth, and skills that widen or sharpen sight. What is never sent cannot be shown by a modified client, so this is also anti-cheat. It refines the AOI of RFC-0014 from a radius into perception per viewer. Per-viewer LOS has a cost that RFC-0022's `town` scenario must measure.
- **Memory:** the world map and the minimap show only explored land. Exploring is remembered per character, and a map item carries the explored area of whoever drew it, so maps are how memory is shared and sold.
- **Touches:** RFC-0009 (terrain cells), RFC-0014, RFC-0017, RFC-0024 (light), Cartography below.
- **Accepted (2026-12-30):** [RFC-0066](../rfcs/0066-field-of-view.md) builds the first layer (cone, closeness and walls) and leaves the memory for later.

## A large web of skills (150+)

*Noted 2026-12-19.*

Many more skills than classic UO's 58, which relate to each other in a web, not a tree (pillar A2).

- **Skills are data.** Each skill is a definition entity, and its relations to other skills are pairs:
  - `(EasesLearning, other)` with a factor: a martial master gains a new weapon skill faster;
  - `(AdvancedOf, base)`: an advanced skill that requires its base, and may replace it;
  - `(CombinesInto, result)`: two skills that merge into one past a level.
- **Attributes can be skills.** Some are trainable and some are not; something in the world can unlock one. A player with the essence of the Demonic Eye could train Vision, which then feeds perception (fog of war, above). Essences are things in the world (items, marks, relations), not a menu choice.
- **Cartography:** drawing a map of the land you explored, copying a map, joining maps, and maybe forging false ones. Maps are the item that turns on the minimap for their region (above). They can be traded, stolen and wrong, like knowledge in RFC-0038.
- **Caps need rethinking.** RFC-0015's 700.0 total cap was made for 58 skills. With 150+, the cap and the gain odds must be redesigned, likely together with the web (eased learning, merging).
- **Touches:** RFC-0015, RFC-0017 (§ skills, capability bit 3), RFC-0010, RFC-0038.

## Weapon reach, shown as a subtle circle

*Noted 2026-12-20.*

Every weapon has a reach, and the client draws it around the player as a subtle gray circle, as in League of Legends, so a fighter sees at a glance whom they can hit.

| Weapons | Reach |
| :--- | :--- |
| Most weapons | 1.5 tiles (half steps) |
| Reach weapons (spears, halberds) | 2 to 3 tiles |
| Some short or exotic weapons, and fists | 1 tile |
| Bows and crossbows | a minimum of 2.5 to 3 tiles, a maximum of 8 to 16 |

- Fractional reach needs positions finer than a tile: the half steps of fine movement (RFC-0031).
- A minimum range for bows makes closing in a real counter to archers.
- Reach is a property of the weapon (its kind and maybe its length), not a branch per weapon type (pillar B1).
- **Touches:** RFC-0023 (combat), RFC-0031 (fine movement), RFC-0017 (drawing the circle).

## No "chat mode" by default: the keyboard is for shortcuts

*Noted 2026-12-20.*

The classic client sends any typed letter to the chat line, so letters cannot be shortcuts. The shard client drops that mode: chat opens with a key (Enter, or `K` / `Y`) and closes after sending, and every other key is free for interface shortcuts (inventory, map, skills, abilities).

- **Touches:** RFC-0017 (client input).

## Gameplay-altering item effects and power-ups

*Noted 2026-12-28.*

Items, equipment and power-ups should carry effects that substantially change how abilities and combat play — not just flat stat or damage bonuses:

- **Skill / ability duration:** extend or shorten how long an active skill, buff or effect lasts.
- **Skill / ability cooldown:** speed up or alter the cadence between activations.
- **Area of effect (AoE):** widen or reshape an ability's radius and reach.
- **Projectile speed:** e.g., a magical quiver granting `+50%` projectile speed to your arrows.
- **Composable modifiers:** model these levers as data-driven integer modifiers (permille or deltas) on items, talismans and effects — no item-vs-item branches (pillar B1 / ECSR components).

- **Touches:** [RFC-0006](../rfcs/0006-design-pillars.md) (pillar B1), [RFC-0023](../rfcs/0023-combat-and-death.md) (combat), [RFC-0061](../rfcs/0061-magic-traditions-professions-and-ability-layer.md) (magic traditions and ability layer), [RFC-0062](../rfcs/0062-six-material-tiers-numbers-items-and-resonance.md) (numbered items, talismans and set resonance).
