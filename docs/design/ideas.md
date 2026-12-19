# Ideas Not Yet Designed

- **Status:** Living list. Each entry is an owner's idea, noted so it is not lost. It is not settled design; when the owner takes one up, it moves into a design document or an RFC and leaves this list.

| Idea | Noted | What it could mean | Touches |
| :--- | :--- | :--- | :--- |
| **Paperdolls for monsters** | 2026-12-19 | Double-clicking a creature opens a paperdoll of its body and of what it wears and carries: a goblin in a stolen helmet with a looted sword, a troll's club, a dragon's hoard-scarred hide. Monsters already wear items through `EquippedOn` (pillar B1, material physics), so what they wear is real and can be looted, broken or stolen. The classic client draws paperdolls only for human bodies (`0x88`, RFC-0016 §3), so this needs a server-driven gump (RFC-0010) or the shard client (RFC-0017), with art per body. | RFC-0010, RFC-0016, RFC-0017, RFC-0035 (descriptors could read the same worn items) |
