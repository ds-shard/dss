# RFC-0013: Character Creation, Slots and Deletion

- **Status:** Accepted (2026-12-11)
- **Amends:** [RFC-0012](0012-accounts-and-characters.md) §4 (five slots; a character is made on the creation screen, not on the first `0x5D`)
- **Amended by:** [RFC-0015](0015-skills.md) §2 (the starting skills chosen on the screen are kept), [RFC-0036](0036-clients-served.md) §1 (no client older than 7.0.18 reaches the creation screen; races are read as from 7.0.0), [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1 (§2: the starting attributes give way to the race's substats), [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §1 (§2: the three races of UO give way to the six of Rafdonia)
- **Owner:** `uo-world` (creation screen handlers, appearance rules), `uo-ecsr` (`CharacterLook`, `DeleteCharacter`), `uo-protocol` (`0x00`/`0xF8`, `0x83`, `0x85`, `0x86`, `0x53`, `0x2E`), `uo-db` (op-log code 107)
- **Depends on:** RFC-0012 (accounts and characters), RFC-0008 (op-log)

## Context

RFC-0012 bound one character to each account. Its first `0x5D` made the character from the prefab, named after the account, with no way to choose a name, a body or clothes, and an account could never have a second character. The client's character screen (create, pick, delete) had no server side.

## Decision

### 1. Slots

- An account has five slots (`CHARACTER_SLOTS`). `0xA9` and `0x86` list them by slot index; an empty name is a free slot. A new account sees five free slots, and the client opens the creation screen.
- A guest (no database) keeps the RFC-0012 behaviour: one slot named after its login, and `0x5D` makes a mobile for the session.

### 2. Creating a character (`0x00` and `0xF8`)

> Amended by [RFC-0058](0058-three-pillar-stats-substats-and-countdown.md) §1, accepted 2026-12-30, not built yet: the starting attributes give way to the race's substats.

> Amended by [RFC-0060](0060-six-races-and-divergent-growth-systems.md) §1, accepted 2026-12-30, not built yet: the three races of UO give way to the six of Rafdonia.

- Clients from 7.0.16 on send `0xF8` (106 bytes, four skills); older ones send `0x00` (104 bytes, three skills). Both decode to one `CharacterCreation`.

  > Amended by [RFC-0036](0036-clients-served.md) §1: the shard serves clients from 7.0.18 only, which send a 106-byte `0xF8`. Before 7.0.18, ClassicUO sends `0xF8` at 104 bytes (from 7.0.16) or `0x00`; `uo-protocol` still decodes both.

- The shard ignores the slot the client asks for and uses the account's first free slot. With none free it disconnects (the screen never offers creation then).
- The name is tidied (trimmed, single spaces) and must be 2 to 16 ASCII letters in at most three words. Otherwise `0x53` popup `NameInvalid` (`0x0A`). A name another character on the shard already has, ignoring case, gets `CharacterExists` (`0x02`). After a popup the client goes back to the login screen.
- The look is settled by `appearance::settle_look`, so a tampered client can only make what the real screen could:
  - Race and sex come from one byte: female when odd; from 7.0.0.0 on, `0..4` are human and other races follow in pairs; older clients count every race in pairs. Bodies: human `0x190`/`0x191`, elf `0x25D`/`0x25E`, gargoyle `0x29A`/`0x29B`.

    > Amended by [RFC-0036](0036-clients-served.md) §1: every client the shard serves counts races as from 7.0.0, so `settle_look` takes no version.

  - Skin and hair hues are clipped to the race's range or list; clothes hues to the dye range `2..=1001`. The skin hue gets `0x8000`.
  - Hair, beards and horns outside the race and sex's list are dropped (bald, no beard). Women and elves get no beard.
  - Stats are kept when each is `10..=60` and they add up to 90 (four skills) or 80 (three); otherwise 10 each.
  - Humans and elves start in a shirt, and long pants or a skirt, in the colors chosen. Gargoyles start with nothing.
  - A human or elf whose starting skills include Swordsmanship, Mace Fighting or Fencing also holds the weapon of the highest of them, as ModernUO gives it: a katana (`0x13FF`), a club (`0x13B4`) or a kryss (`0x1401`) on the one-handed layer; a tie goes in that order. Gargoyles wait for their own weapons.
- The settled look is logged inside `CreateCharacter` (`look`), so a replay builds the same character whatever the rules are by then. Records written before this RFC have no `look` and replay with the prefab's defaults.
- The new character is then logged in (`LogIn`) and enters the world with the same packets as `0x5D`, plus one `0x2E` for each item it wears.
- ~~Skills, profession and starting city are read but not used yet: the shard has no skill system and one spawn point.~~ Skills are kept since [RFC-0015](0015-skills.md) §2; profession and starting city are still read and not used.

### 3. Picking a character (`0x5D`)

- With an account, `0x5D` names a slot. An empty slot gets popup `CharacterNotFound`. A session that already has a character in the world is ignored. RFC-0012's automatic creation on the first `0x5D` is gone.

### 4. Deleting a character (`0x83`)

- The request carries a password field. A typed password must match the digest the login checked (`0x85` `PasswordInvalid` otherwise); for the relay path the `0x91` password, already matched to the `0x80` one, is kept as that digest. A blank field is accepted, because ClassicUO always sends it blank and the session already proved the password at login and is the account's only one in the game.
- An empty slot gets `CharacterNotFound`; the session's own character in the world gets `BeingPlayed`.
- Otherwise `DeleteCharacter` (op-log code 107, payload `{"mobile", "result"}`) removes the character with everything it wears and everything inside those items. Its actor is the character, so it replays like `LogOut`.
- The client always gets `0x86` with the slots as they are now, after the `0x85` if there is one.

### 5. Refused requests close the connection

- A refused name or deletion changes nothing, but its checks scan every character on the shard. So a connection may have at most three refused creations or deletions (`MAX_REFUSED_CHARACTER_REQUESTS`); the third closes it, and packets already queued from it are ignored. A real client goes back to the login screen after a popup anyway, and a new connection has to pass the login limits of RFC-0012 §2a again.

## Invariants

1. A character's look is decided once, by the shard, and logged with its creation.
2. Character names are unique on the shard, ignoring case.
3. Only an offline character of the session's own account can be deleted, and only with the account password.

## Follow-ups

- ~~Show what other players wear (`0x78` with equipment)~~: RFC-0014.
- ~~A skill system, to keep the skills chosen at creation.~~ [RFC-0015](0015-skills.md).
- Starting cities and professions.
