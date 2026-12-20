# RFC-0004: Gameplay ↔ Wire-Byte Couplings & the ECSR Projection Boundary

- **Status:** Accepted
- **Owners:** `crates/uo-world`, `crates/uo-protocol`, `crates/uo-ecsr`, `crates/uo-types`
- **Related:** [RFC-0001](0001-ecsr-not-a-tree-architecture.md), [RFC-0002](0002-uo-network-protocol-quirks.md), [RFC-0005](0005-pol-lessons-for-rhizomatic-ecsr.md)

## Context

In Ultima Online, the client is **not** a dumb renderer consuming an abstract state stream. Nearly thirty years of OSI/EA patches (faithfully replicated by **ClassicUO**) embed gameplay state machines, physics/timing constants, UI triggers, and semantic overloads directly inside wire bytes, magic graphic IDs, bit positions, and packet ordering.

A naive "clean ECS" server that assumes gameplay mechanics are completely independent of wire bytes will trigger silent desyncs, frozen movement, inverted animations, broken corpses, invisible poison, or wrong stats in ClassicUO. Conversely, letting UO byte quirks leak into `uo-ecsr` destroys domain clarity and makes multi-version client support impossible.

This RFC answers the core architectural question:

> **Which non-networking gameplay mechanics depend on specific client bytes, bitfields, magic IDs, or packet side effects — and where does the architectural boundary sit so `uo-ecsr` stays 100% wire-agnostic?**

Every fact below was audited directly against local **ClassicUO** (`src/ClassicUO.Client/`) and **ModernUO** (`Projects/Server/`, `Projects/UOContent/`) source trees.

---

## 1. Audited Gameplay ↔ Wire-Byte Couplings

### 1.1 Animations (`0x6E` Legacy vs `0xE2` NewMobileAnimation & Body-Type Tables)

| Dimension | Legacy `0x6E` (`CharacterAnimation`, 14 bytes) | SA+ `0xE2` (`NewMobileAnimation`, 10 bytes, `>= 7.0.0.0`) |
| :--- | :--- | :--- |
| **Wire fields** | `serial(4)`, `action(u16)`, `frame_count(u16)`, `repeat_count(u16)`, `reverse(bool)`, `repeat(bool)`, `delay(u8)` | `serial(4)`, `anim_type(u16)`, `action(u16)`, `delay/mode(u8)` |
| **Semantic model** | **Raw body-group action ID.** The server MUST know the mobile's body category (Human / Monster / SeaMonster / Animal / Mounted / Gargoyle+Flying) and compute the exact integer table index. | **High-level semantic `(type, action, mode)` tuple.** The client translates `(type, action, mode)` via `Mobile.GetObjectNewAnimation` using its local `AnimationGroupsType` and `IsMounted` / `IsGargoyle` / `IsFlying` state. |
| **Boolean inversion quirk** | Byte 11 is **`reverse`** (`!forward`): ClassicUO parses `bool forward = !p.ReadBool()` (`PacketHandlers.cs:2420`); ModernUO writes `writer.Write(!forward)` (`OutgoingMobilePackets.cs:334`). | Always `forward: true` (`PacketHandlers.cs:5609`). |

**Concrete gameplay couplings verified in source:**
- **Body-type action translation:** In `ClassicUO/Game/GameObjects/MobileAnimation.cs:522-800` & `:1508-2070`, the same combat swing or spell cast maps to completely different animation groups depending on `AnimationGroupsType` (`Human`, `Monster`, `Animal`, `SeaMonster`), whether `mobile.IsMounted` is true (e.g., `0xE2` type `0` attack maps to groups `26..29` mounted vs `9..14, 18..19, 31` unmounted, and `71..72` when `IsGargoyle && IsFlying`; `MobileAnimation.cs:1640-1710`), and special graphic overrides (e.g., `0xE2` type `1`/`2` sets `repeat: true` specifically when `mobile.Graphic == 0x0015` giant serpent; `PacketHandlers.cs:5608`).
- **Gargoyle flying remap in `0x6E`:** ModernUO's `Mobile.Animate` (`Mobile.cs:6753-6780`) must remap legacy `0x6E` human action IDs when `Body.IsGargoyle` (e.g., `9..11 -> 71`, `12..14 -> 72`, `20 -> 77`, `34 -> 78`, `200..270 -> 75` while flying vs `17`/`16` grounded, forcing `frameCount = 10`).
- **Ghost body graphics drive client animation + death state:** ClassicUO infers `Mobile.IsDead` (`Mobile.cs:132-141`) directly from `Graphic` (`0x0192`, `0x0193`, `0x025F`, `0x0260`, `0x02B6`, `0x02B7`) and remaps ghost graphics back to living body graphics for animations (`MobileAnimation.cs:54-80`).

### 1.2 Mobile Status Flags Bit-Meaning Shift (`0x77` / `0x78` / `0x20` & `0x17`)

The single `flags: u8` byte carried in **`0x20` (DrawGamePlayer)**, **`0x77` (MobileMoving)**, and **`0x78` (MobileIncoming)** underwent a **breaking bit-meaning change** at **Stygian Abyss (`ClientVersion >= 7.0.0.0`)**:

| Bit | Mask | Pre-SA (`< 7.0.0.0`) | SA+ (`>= 7.0.0.0`) | Client Gameplay Effect (ClassicUO) |
| :--- | :--- | :--- | :--- | :--- |
| 0 | `0x01` | `Frozen` / `Paralyzed` | `Frozen` / `Paralyzed` | Blocks client walk input (`Mobile.IsParalyzed`, `Mobile.cs:124`) |
| 1 | `0x02` | `Female` | `Female` | Paperdoll / body sex hint |
| **2** | **`0x04`** | **`Poisoned`** (green HP bar) | **`Flying` (Gargoyle)** | **REPURPOSED BIT!** `EntityFlags.cs:13-14` aliases `Poisoned = 0x04` and `Flying = 0x04`. ClassicUO `Mobile.cs:126-145`: `IsPoisoned` uses `_isSA_Poisoned` on `>= 7.0.0.0` (ignoring bit `0x04`), while `IsFlying` checks `Version >= 7.0.0.0 && (Flags & 0x04) != 0`! |
| 3 | `0x08` | `YellowBar` (blessed/invul) | `YellowBar` (blessed/invul) | Yellow healthbar (`Mobile.IsYellowHits`, `Mobile.cs:125`) |
| 4 | `0x10` | `IgnoreMobiles` | `IgnoreMobiles` | Allows client pathing/walking through other mobiles (`Mobile.cs:130`) |
| 5 | `0x20` | `Movable` (items) | `Movable` (items) | Used on item flags (`0x1A`/`0xF3`) |
| 6 | `0x40` | `WarMode` | `WarMode` | Renders combat stance/idle animation (`Mobile.InWarMode`, `Mobile.cs:147`) |
| 7 | `0x80` | `Hidden` | `Hidden` | Renders mobile semi-transparent/translucent to self/staff |

**Consequences for game mechanics:**
1. **Poison on SA+ clients (`>= 7.0.0.0`) MUST be projected via packet `0x17` (`NewHealthbarUpdate`, 12 bytes)** (`[0x17, 0x000C, serial, count=1, type=1 (Poison), level(u8)]`), NOT bit `0x04`! Setting bit `0x04` for a poisoned mobile on a 7.0+ client makes a Gargoyle **fly** (changing movement speed to mounted speed in `Mobile.cs:723`, lifting overhead text by 22px in `Mobile.cs:941-943`, and playing flying animation group 19 in `MobileAnimation.cs:132-135`), while showing **no green poison bar**!
2. **Per-observer encoding:** A single shard serving both `< 7.0.0.0` and `>= 7.0.0.0` clients MUST compute `flags` per observer `ClientVersion` (just as ModernUO's `OutgoingMobilePackets.cs:155-162` caches both `GetPacketFlags(false)` and `GetPacketFlags(true)`).
3. **`0x78` MobileIncoming equipment hue encoding shift at `>= 7.0.33.1` (`NewMobileIncoming`):**
   - `< 7.0.33.1`: `item_id` is masked `& 0x7FFF`; bit `0x8000` signals whether a 2-byte `hue` follows (`hue == 0` omits the 2 hue bytes).
   - `>= 7.0.33.1`: `item_id` uses all 16 bits (`& 0xFFFF`) and 2-byte `hue` is **always** written (`OutgoingMobilePackets.cs:618-661`).

### 1.3 Login & World-Entry Ordering and Hidden Client Side Effects

World entry packets are not commutative; ClassicUO executes deep gameplay state transitions as side effects of receiving them:

1. **`0x1B` (`LoginConfirm` / `EnterWorld`, `PacketHandlers.cs:883-954`):**
   - Calls `world.CreatePlayer(serial)` — **MUST arrive before `0x20`**, because `0x20` silently returns if `world.Player == null` (`PacketHandlers.cs:1159`).
   - If `world.Map == null`, defaults `world.MapIndex = 0` (Felucca) (`PacketHandlers.cs:896-899`).
   - Immediately auto-sends `0x09` (SingleClick self), `0x34` (SkillsRequest), `0xBD` (ClientVersion), and `0xBF(0x05/0x0B)` (WindowSize/Language).
   - If `world.Player.IsDead` (ghost graphic), switches season to `Season.Desolation` + music `42`.
2. **`0xBF(0x08)` (`MapChange`, `PacketHandlers.cs:4199-4202`, `World.cs:123-168`):**
   - If sent **before `0x1B`** (when `world.Map == null`), ClassicUO loads the target facet cleanly on the first try without touching `world.Player` (`World.cs:164-168`), and `0x1B` skips the default `MapIndex = 0`.
   - If sent **after `0x1B`** for a non-Felucca facet (`MapIndex != 0`), ClassicUO destroys Map 0, clears all loaded entities (`InternalMapChangeClear(true)`), loads the new map, re-places the player, and calls `Player.ClearSteps()` (`World.cs:128-163`).
   - ModernUO's `DoLogin` (`IncomingAccountPackets.cs:269-307`) sends `0x1B` → `0xBF(0x08)` → `0xBF(0x18)` (MapPatches) → `0xBC` (Season) → `0xB9` → `ResetMovementState()` → `0x20` → `0x78(self, self)` → `0x11` → `0x72` → AOI entities → `0x55` → `0x5B` → `0xBF(0x08)`. Because `World.cs:128` guards `if (MapIndex != value)`, a repeated `0xBF(0x08)` with the same facet is a safe no-op in ClassicUO while keeping legacy OSI clients synchronized.
   - **Equip visibility:** `0x20` only updates the player's body; sending **`0x78` (MobileIncoming for self)** before `0x55` is required so the client knows the player's backpack (`Layer 0x15`), mount (`Layer 0x19`), hair, and equipped gear.
3. **`0x20` (`DrawGamePlayer` / `UpdatePlayer`, `PacketHandlers.cs:6416-6480`) — High-Impact Side Effects:**
   Sending `0x20` at ANY time (login, teleport, polymorph, death/resurrection, resync) **unconditionally** executes:
   - **`world.Player.CloseBank()`** (`:6438`) — closes the player's open bank container gump.
   - **`world.Player.Walker.DenyWalk(0xFF, -1, -1, -1)`** (`:6444`) — clears all predicted walk steps and **resets client `WalkSequence = 0`** (`WalkerManager.cs:108-123, 189-198`)! **Invariant:** Whenever the server sends `0x20` to a player, the server MUST simultaneously reset that session's expected movement sequence to `0` (mirroring ModernUO's `ns.ResetMovementState()` in `Mobile.cs:2543` and `IncomingAccountPackets.cs:279`), or the player's very next step (`seq = 0`) will be rejected!
   - **Auto-season switch on death/resurrection** (`:6463-6473`): changing `Graphic` between living and ghost IDs automatically flips `Season.Desolation` / `OldSeason`.
   - **`world.Player.CloseRangedGumps()`** (`:6476`), `world.Weather.Reset()` (`:6450`), and `world.Player.UpdateAbilities()` (`:6478`).
4. **`0x55` (`LoginComplete`, `PacketHandlers.cs:2235-2272`):**
   - Transitions `LoginScene → GameScene` (requires `world.Player != null`).
   - Triggers automatic client requests: `0x34` (MobileStatus), `0x34` (Skills), `0x06` (delayed DoubleClick self → paperdoll), `0xBF(0x0F)` (ClientType), and `0xC8` (ClientViewRange).

### 1.4 Movement Coupling: Turn-Without-Step, Client Prediction, Sequence Reset & Timing Buckets

Movement is the tightest gameplay↔wire coupling in Ultima Online:

1. **Turn-without-step on facing change:**
   - Both turns and tile advances use identical `0x02` (`MoveRequest`) / `0x22` (`MoveAck`) packets (`WalkerManager.cs:5-7`).
   - If the requested 3-bit facing (`raw_dir & 0x07`) differs from the mobile's current facing, the mobile **turns in place** (XY unchanged) at **0 ms server movement cost** (`Movement.cs:32`, `Mobile.cs:4338-4342`, `MovementThrottle.cs:573-583`) and still consumes a sequence number!
   - If facing already matches, the mobile steps 1 tile in that direction (with bit `0x80` indicating running).
2. **Client-side prediction window (`MAX_STEP_COUNT = 5`) & sequence wrap (`255 -> 1`):**
   - ClassicUO predicts up to **5 unacknowledged moves** ahead (`Constants.cs:16`, `WalkerManager.cs:15-18`, `MovementThrottle.cs:47-51`).
   - Client starts at `WalkSequence = 0` on login or after any `0x21` (`DenyWalk`) or `0x20` (`DrawGamePlayer`). On overflow, sequence wraps **`255 -> 1` (skipping `0`)** so `0` unambiguously means reset/initial state (`MovementThrottle.cs:273-278`).
   - If `0x22` (`ConfirmWalk`) arrives with a sequence not matching ClassicUO's pending `StepInfos` queue, ClassicUO enters `isBadStep`, sets `WalkingFailed = true`, and automatically transmits `0x22` (`Send_Resync`) (`WalkerManager.cs:144-186`). It does not walk again until `0x20` or `0x21` arrives, so the shard answers that `0x22` with `0x20` and restarts the session's expected sequence at `0` (`uo-world` `handle_resync_request`).
   - **Silent-drop-until-seq-0 anti-hop guard (POL `pol/movement.cpp:133-146`):** After sending `0x21` (`MoveReject`) and resetting expected sequence to `0`, in-flight `0x02` packets that were already queued by the client's 5-step prediction window will still arrive with `seq != 0`. Silently dropping them until `seq == 0` arrives (rather than spamming repeated `0x21` rejects for every stale packet) prevents client rubberband/hopping loops!
   - `0x22` (`ConfirmWalk`) also carries the player's **Notoriety byte** (ClassicUO strips bit `0x40` and updates `world.Player.NotorietyFlag`; `PacketHandlers.cs:1206-1213`).
   - **Update Range (`0xC8`) ordering (POL `pol/network/client.cpp:756-776`):** Whenever the server expands a client's view range, send `0xC8` **before** spawning newly in-range entities, or the client drops out-of-old-range spawns.
3. **Hardcoded retail timing buckets (Client vs Server anti-speedhack coupling):**
   Both ClassicUO (`MovementSpeed.cs:9-25`, `WalkerManager.cs:9-13`) and ModernUO (`Movement.cs:32-36`, `Mobile.cs:4426-4434`, `MovementThrottle.cs`) share exact millisecond step budgets:

   | Mode | Delay per tile | Max rate | Client trigger |
   | :--- | :---: | :---: | :--- |
   | Turn in place | `0 ms` server (`80 ms` / `45 ms` client rotation) | — | Direction `!=` current facing |
   | Foot Walk | **400 ms** | 2.5 tiles/s | No `Layer 0x19` mount, `!IsFlying`, bit `0x80 == 0` |
   | Foot Run | **200 ms** | 5.0 tiles/s | No `Layer 0x19` mount, `!IsFlying`, bit `0x80 == 1` |
   | Mounted / Flying Walk | **200 ms** | 5.0 tiles/s | Equipped item on `Layer 0x19` (or SA `IsFlying` / `SpeedMode`), bit `0x80 == 0` |
   | Mounted / Flying Run | **100 ms** | 10.0 tiles/s | Equipped item on `Layer 0x19` (or SA `IsFlying` / `SpeedMode`), bit `0x80 == 1` |

   - **Speed-mode packet coupling (`0xBF(0x26)`):** ClassicUO (`Mobile.cs:721-723`) accelerates an unmounted mobile to mounted speeds when `SpeedMode` is `FastUnmount` / `FastUnmountAndCantRun` or `IsFlying` is set. If server gameplay buffs a mobile's speed without informing the client (via `Layer 0x19`, SA `0x04` Flying, or `0xBF(0x26)`), the client keeps pacing at 400/200 ms; conversely, if the client thinks it is mounted while the server thinks it is not, `MovementThrottle` will reject/flag the player as a speedhacker!

### 1.5 Containers, Equipment, Mount Layer `0x19`, and Corpses (`0x2006` + `0x89`)

1. **Grid Index Byte at `ClientVersion >= 6.0.1.7` (`ContainerGridLines`):**
   - **`0x08` (`DropReq`, C→S):** 14 bytes `< 6.0.1.7`, **15 bytes** `>= 6.0.1.7` (extra `grid_index: u8` inserted immediately before `dest_container: Serial`; `OutgoingPackets.cs:547-631`, `IncomingItemPackets.cs:69-81`).
   - **`0x25` (`UpdateContainedItem`, S→C):** 20 bytes `< 6.0.1.7`, **21 bytes** `>= 6.0.1.7` (`OutgoingContainerPackets.cs:151-165`, `PacketHandlers.cs:1573-1576`).
   - **`0x3C` (`UpdateContainedItems`, S→C):** 19 bytes/item `< 6.0.1.7`, **20 bytes/item** `>= 6.0.1.7` (`OutgoingContainerPackets.cs:179-205`, `PacketHandlers.cs:2106-2109`).
   - **`0x24` (`OpenContainer`, S→C):** 7 bytes `< 7.0.9.0` (High Seas), **9 bytes** `>= 7.0.9.0` with trailing `0x007D` (`OutgoingContainerPackets.cs:115-123`). Sending `gump_id = 0xFFFF` (`-1`) opens a **Spellbook** instead of a normal container (`OutgoingContainerPackets.cs:27`).
2. **Layer `0x19` (`Layer::Mount`) is a Client Gameplay Switch:**
   - ClassicUO does **not** have a "mounted" boolean packet. Instead, `Mobile.IsMounted` (`Mobile.cs:171-184`) literally checks `FindItemByLayer(Layer.Mount) != null && !IsDrivingBoat && it.GetGraphicForAnimation() != 0xFFFF`!
   - Equipping a synthetic mount item on **`Layer 0x19`** (via `0x78` or `0x2E`) simultaneously switches the client's movement speed from 400/200 ms to **200/100 ms**, switches all movement/combat animations to mounted groups, renders the mount sprite beneath the rider, and adjusts overhead text Y offset (`Mobile.cs:945-948`).
   - Special magic graphic `0x3E96` on `Layer 0x19` is hard-coded as `IsDrivingBoat` (`Mobile.cs:186-194`), suppressing mounted state!
3. **Corpse Triple-Overload (`0x2006` + `Amount = Body` + `0x89` `Layer + 1` + `0x3C`):**
   - **Magic graphic `0x2006`:** ClassicUO defines `Item.IsCorpse => Graphic == 0x2006` (`Item.cs:125-126`) and refuses to process `0x89` (`CorpseEquipment`) for any other graphic (`PacketHandlers.cs:3120-3123`).
   - **Repurposed fields on world item (`0x1A`/`0xF3`):** For a `0x2006` item, the **`Amount`** field holds the deceased mobile's **Body ID** (`Item.cs:403-406`: `else if (IsCorpse) return Amount;`), and the **`Direction`/`Layer`** byte holds the corpse's facing direction (`Item.cs:491`).
   - **1-based layer offset in `0x89` (`CorpseEquipment`):** Every `(layer, serial)` entry encodes **`layer + 1`** because `0x00` (`Layer.Invalid`) terminates the list (`CorpsePackets.cs:45-65`, `PacketHandlers.cs:3127-3141`: `item.Layer = layer - 1`).
   - **Packet ordering & `0x3C` interaction:** `0x89` carries only `(layer + 1, serial)` with NO graphic or hue, so the server MUST send `0x1A`/`0xF3` (corpse body) plus both `0x89` (visual equipped layers) and `0x3C` (item graphics/hues/contents). ModernUO sends `0x89` then `0x3C` (relying on ClassicUO passing `remove_unequipped: true` for `0x2006` at `PacketHandlers.cs:2120, 6501` to preserve `0x89` layered items); POL sends `0x3C` before `0x89` (`pol/ufunc.cpp:604-612`) so copied visual items (hair/clothes) already have graphics before `0x89` mounts them on layers. Both orders work in ClassicUO (`0x89` calls `GetOrCreateItem` while `0x3C` preserves `Layer != 0`), with `0x3C` → `0x89` safest on legacy OSI clients.

### 1.6 Skills (`0x3A` — 1-Based Full List vs 0-Based Single Delta!)

Packet **`0x3A` (`UpdateSkills`)** has an infamous **off-by-one indexing asymmetry** between full list and single delta updates (`OutgoingPlayerPackets.cs:119-176`, `PacketHandlers.cs:1921-2010`):

| `0x3A` Type Byte | Meaning | Skill ID Wire Encoding | Cap Included? | Terminator | Side Effect |
| :--- | :--- | :--- | :---: | :---: | :--- |
| `0x00` | Full list (no caps) | **`SkillID + 1` (1-based!)** | No | `0x0000` | Opens gump only if `SkillsRequested` |
| `0x02` | Full list (with caps) | **`SkillID + 1` (1-based!)** | Yes | `0x0000` | Opens gump only if `SkillsRequested` |
| `0x01` / `0x03` | Full list (force-open gump) | 0-based (`id--` skipped!) | `0x03` only | EOF | **Auto-opens Skills Gump** (`PacketHandlers.cs:1969`) |
| **`0xDF`** | **Single skill delta (with cap)** | **`SkillID` (0-based!)** | **Yes** | None (13B) | Updates 1 skill in place |
| `0xFF` | Single skill delta (no cap) | **`SkillID` (0-based!)** | No | None (11B) | Updates 1 skill in place |
| `0xFE` | Custom skill name table | Sequential `0..count-1` | N/A | Count | Replaces client's entire local skill definitions! |

- ClassicUO explicitly executes `if (type == 0 || type == 0x02) { id--; }` (`PacketHandlers.cs:2004-2007`) because `0x0000` is the sentinel terminator for `0x00`/`0x02`.
- All skill values (`realVal`, `baseVal`, `cap`) are fixed-point tenths (`u16` = `value * 10`, e.g., `100.0` → `1000`).

### 1.7 Mobile Status (`0x11`) Version Tiers & Non-Self Vital Normalization (`0x11` / `0xA1`–`0xA3` / `0x2D`)

1. **Information-hiding normalization for non-self mobiles:**
   - When `beholder != beheld`, ModernUO sends `0x11` at **`version = 0` (43 bytes)** and normalizes `Hits` to a **0..100 percentage** (`cur * 100 / max`, `max = 100`) (`OutgoingMobilePackets.cs:166-196, 460-464, 511`); POL similarly normalizes non-self vitals on a **0..1000 basis** (`pol/network/cliface.cpp:74`, `statmsg.cpp:251`) for finer healthbar granularity while still hiding exact max HP.
   - The same normalization applies to `0xA1` (Hits), `0xA2` (Mana), `0xA3` (Stamina), and `0x2D` (All Attributes) when broadcast to non-self observers (except party members / staff who receive exact values). Without this projection rule, clients/assistants can read exact raw boss HP pools!
2. **Reversed `(cur, max)` vs `(max, cur)` field order!**
   - **`0x11` (`MobileStatus`):** writes **`(Hits, HitsMax)`** (`reverse: true`; `OutgoingMobilePackets.cs:511`, `PacketHandlers.cs:500-501`).
   - **`0xA1` / `0xA2` / `0xA3` / `0x2D`:** writes **`(Max, Current)`** (`reverse: false`; `OutgoingMobilePackets.cs:220, 245, 270, 296-298`, `PacketHandlers.cs:3411-3453`)! Swapping these breaks every healthbar in ClassicUO.
3. **`0x11` self-status version tiers (`OutgoingMobilePackets.cs:38-42, 467-575`, `PacketHandlers.cs:518-680`):**
   - **Type `0` (43 B):** Compact status (other mobiles: name, normalized hits, `can_rename`).
   - **Type `3` (70 B):** Pre-AOS self (female, Str/Dex/Int, Stam, Mana, Gold, Armor, Weight, StatCap, Followers). Note: for `type < 5`, ClassicUO **fabricates `WeightMax` client-side** (`7 * (Str >> 1) + 40` on `>= 5.0.0a`, `Str * 4 + 25` on `< 5.0.0a`; `PacketHandlers.cs:626-638`)!
   - **Type `4` (88 B, AOS):** Adds Fire/Cold/Poison/Energy resists, Luck, Damage min/max, Tithing.
   - **Type `5` (91 B, ML):** Inserts `MaxWeight(u16)` and **1-based `RaceID + 1`** (`1 = Human, 2 = Elf, 3 = Gargoyle`; ClassicUO maps `0 -> 1` at `PacketHandlers.cs:619-624`) **between `Weight` and `StatCap`**!
   - **Type `6` (121 B, HS + `ExtendedStatus >= 7.0.30.0`):** Appends 15 extra `i16` AOS combat/cap stats (HitChance, DefenseChance, SwingSpeed, SpellDamage, FCR, FC, LMC, LRC, resist caps, etc.).

### 1.8 Targeting (`0x6C`), Gumps (`0xDD`/`0xBF(0x04)`), and Clilocs (`0xC1` vs `0xCC` vs `0xAE`)

1. **Target Cursor (`0x6C`, 19 bytes) client state machine:**
   - Server sends `[0x6C, allow_ground(u8), cursor_id(u32 BE), flags(u8), 0x00 * 12]` (`OutgoingTargetPackets.cs:57-72`).
   - `flags`: `0 = Neutral`, `1 = Harmful`, `2 = Beneficial`, **`3 = Cancel`**.
   - **Cancel quirk (ClassicUO issue #1373, `TargetManager.cs:157-183`):** When the server sends `flags = 3` (`SendCancelTarget`, `OutgoingTargetPackets.cs:48-55`), ClassicUO automatically emits a cancellation `0x6C` back to the server using the **previous** `_targetCursorId` before storing the new `cursorID`. The server MUST track an active per-session `TargetRequest { cursor_id, allow_ground, flags, kind }` and validate incoming `0x6C` responses against it (ignoring stale/cancelled cursor IDs and validating target range/LOS/visibility server-side!).
   - **Multi placement (`0x99`):** 26 bytes `< 7.0.9.0`, **30 bytes** `>= 7.0.9.0` (+4 trailing zero bytes; `OutgoingTargetPackets.cs:30-43`).
2. **Mixed UTF-16 Endianness across Speech & Cliloc packets:**
   - **`0xAE` (`UnicodeMessage`):** Text is **Big-Endian UTF-16** NUL-terminated; `name` is 30-byte Latin-1 (`OutgoingMessagePackets.cs:231`).
   - **`0xC1` (`MessageLocalized`):** Cliloc `args` (tab `\t`-delimited) is **Little-Endian UTF-16** NUL-terminated (`OutgoingMessagePackets.cs:86`, `PacketHandlers.cs:4778`)!
   - **`0xCC` (`MessageLocalizedAffix`):** `affix` is Latin-1 NUL-terminated, while `args` is **Big-Endian UTF-16** NUL-terminated (`OutgoingMessagePackets.cs:148-149`, `PacketHandlers.cs:4774`) — **the exact opposite endianness of `0xC1`!**
   - **`0xDD` (`CompressedGump`):** Layout is zlib-compressed ASCII; text entries are zlib-compressed `[u16 BE char_count][UTF-16BE chars]` (no NUL terminator).
   - **Gump refresh divergence (`0xB0`/`0xDD` + `0xBF(0x04)`, POL `pol/module/uomod2.cpp:1113`):** Re-sending a gump with the same `gump_id` refreshes in place on ClassicUO, but opens a **duplicate overlapping gump** on official OSI clients. Always send `0xBF(0x04)` (`CloseGenericGump`, `button = 0`) before re-sending an updated gump.
   - **`0x8C` `auth_id` sentinel exclusions (POL `pol/login.cpp:296`, `clientthread.cpp:503-520`):** Besides forbidding `0x0000_0000` (null seed) and `0xEFxx_xxxx` (collides with 21-byte `0xEF` on a shared login+game port), `auth_id` MUST also never be `0xFFFF_FFFF` (collides with UO:KR 4-byte seed triggering `0xE3`).
3. **Hidden UI side effects inside text packets:**
   - **`0xC1`/`0xCC` party gump close (`PacketHandlers.cs:4757-4766`):** Receiving cliloc `1008092` or `1005445` automatically disposes any open `PartyInviteGump` on ClassicUO!
   - **`0xAE` Assist handshake (`PacketHandlers.cs:3589-3605`):** Sending `0xAE` with `serial=0, graphic=0, type=0, font=0xFFFF, hue=0xFFFF, name="system"` triggers an automatic Razor/Assist handshake reply from ClassicUO — never use those sentinel fields for normal system messages (always use `Serial::MINUS_ONE` `0xFFFF_FFFF` and `graphic = 0xFFFF`, as `notatree-uo` already does).

---

## 2. The ECSR Projection Boundary

To preserve our "Not-a-Tree" architecture ([RFC-0001](0001-ecsr-not-a-tree-architecture.md)) without breaking ClassicUO or legacy clients, **`notatree-uo` enforces a strict Projection Boundary between Domain Simulation (`uo-ecsr`) and Client Wire Projection (`uo-world` + `uo-protocol`)**:

```text
  ┌──────────────────────────────────────────────────────────────────────┐
  │ uo-ecsr (100% Wire-Agnostic Domain Simulation — Flecs v4)            │
  │                                                                      │
  │  Pure components & relationships:                                    │
  │   • Position, Facing, Body, Hue, Name, Stats, Vitals, Skills         │
  │   • Status tags/components: WarMode, Poisoned(level), Flying,        │
  │     Frozen, Hidden, Dead, Blessed, IgnoreMobiles                     │
  │   • Relationships: (InFacet, F), (ContainedIn, C), (EquippedBy, M)   │
  │     + EquipSlot(Layer), (Riding, MountEntity), (CorpseOf, Mobile)    │
  │  Domain events (semantic, never packet IDs or bitmasks):             │
  │   • MobileMoved { turned_only }, ActionPerformed(SemanticAction),    │
  │     StatusChanged, ContainerChanged, MobileDied { corpse }           │
  └───────────────────────────────┬──────────────────────────────────────┘
                                  │  Snapshots & Domain Events
                                  ▼
  ┌──────────────────────────────────────────────────────────────────────┐
  │ uo-world (Stateful Client-Projection & Session Layer)                │
  │                                                                      │
  │  Per-Session State (NOT in Flecs components!):                       │
  │   • ClientVersion + capability flags (SA, HS, GridLines, NewIncoming)│
  │   • MoveSequence (`0`, `255 -> 1` wrap) + MovementThrottle credit    │
  │   • ActiveTargetCursor (`cursor_id`, timeout, callback kind)         │
  │   • Known AOI set (tracks when to send `0x78` vs `0x77` vs `0x1D`)   │
  │                                                                      │
  │  Projection Rules (Domain + Observer ClientVersion -> ServerPacket): │
  │   • Flags: `(Poisoned, Flying, ...) + ver.stygian_abyss()`           │
  │       -> `u8` bitmask (`0x04` = Flying vs Poisoned) + `0x17` bar     │
  │   • Animations: `SemanticAction + BodyClass + ver.stygian_abyss()`   │
  │       -> `0xE2` (SA+) or body-table-mapped `0x6E` (legacy)           │
  │   • Vitals: `Vitals + (observer == target)`                          │
  │       -> `0x11` tier 0/3/4/5/6 (0..100 normalized for non-self)      │
  │   • Mounts: `(Riding, Mount)` -> synthetic `Layer::Mount (0x19)`     │
  │   • Corpses: `(CorpseOf, M)` -> `0x2006` + `Amount=Body` + `0x89`    │
  │       (`Layer + 1`) + `0x3C` (with `grid_index` if `>= 6.0.1.7`)     │
  │   • Skills: `SkillId(0-based)` -> `+1` in `0x3A(0x02)`, raw in `0xDF`│
  │   • Side-effect lockstep: emitting `0x20` ALWAYS resets session seq  │
  └───────────────────────────────┬──────────────────────────────────────┘
                                  │  Typed ClientPacket / ServerPacket
                                  ▼
  ┌──────────────────────────────────────────────────────────────────────┐
  │ uo-protocol & uo-net (Pure Binary Framing, Endianness, Huffman, TCP) │
  └──────────────────────────────────────────────────────────────────────┘
```

### Design Laws of the Projection Boundary

1. **No wire bitmasks, packet opcodes, or client versions in `uo-ecsr`.**
   - `uo-ecsr` stores semantic booleans/enums/components (`Poisoned { level }`, `Flying`, `WarMode`, `Hidden`, `Frozen`, `SemanticAction::MeleeSwing`). It NEVER stores a `u8` flags byte, a `ClientVersion`, or a `0x6E`/`0xE2` action integer.
2. **Per-connection wire state machines belong in `uo-world::SessionState`, not Flecs components.**
   - `MoveSequence` (the `255 -> 1` wire ack counter), `MovementThrottle` timing credits, `ActiveTargetCursor`, and `KnownAoiEntities` are properties of a **TCP session observing/controlling a mobile**, not intrinsic RPG properties of the mobile entity.
3. **Every client-side packet side effect is paired atomically inside `uo-world` helper methods.**
   - Example: `ShardState::send_draw_game_player(session, snapshot)` MUST both enqueue `ServerPacket::DrawGamePlayer` (`0x20`) AND reset `session.move_seq = MoveSequence::INITIAL` in a single atomic helper so callers cannot accidentally desync ClassicUO's `WalkerManager`.
4. **Per-observer projection for heterogeneous client versions.**
   - Broadcasts (`0x77`, `0x78`, `0x6E`/`0xE2`, `0x25`/`0x3C`, `0x11`/`0xA1`) MUST project using the **receiving observer's** `ClientVersion` and visibility/relationship to the subject (e.g., `observer == subject` for raw vs normalized HP; `observer.stygian_abyss()` for bit `0x04`).

---

## 3. Verification Audit of Current `notatree-uo` Architecture

> A dated snapshot of the code when this RFC was written; the file and line references below no longer point where those things live, and the [systems map](../systems-map.md) holds the current state. As of 2026-12-19:
> - Findings 1, 3 and 4 are resolved. The move sequence lives in `uo-world`'s session state (`expected_move_seq`). `mobile_flags` takes the viewer's client version, and a war-mode change reaches the mobiles in view as `0x77`. The `ClientVersion` helpers listed in finding 4 exist.
> - Finding 2 was settled another way. Login sends `0x1B` and then `0xBF(0x08)`, ModernUO's order; `0x20` resets the move sequence as it is sent; and a player's own items reach its client as `0x2E`, with no `0x78` for itself (RFC-0013, RFC-0014).
> - Of the packets finding 5 lists as future, all exist except `0xE2`, `0xC1` and `0xCC`. The RFCs that added them own their quirks.

An audit of `crates/uo-types`, `crates/uo-protocol`, `crates/uo-ecsr`, and `crates/uo-world` confirms that the crate dependency DAG (`boundary-guard`) is **100% clean** (`uo-ecsr` depends strictly on `uo-types`), while identifying **5 concrete boundary/projection findings** to address as gameplay features expand:

| # | Location | Finding | Severity | Recommended Action |
| :--- | :--- | :--- | :---: | :--- |
| 1 | `crates/uo-ecsr/src/components.rs:141-146` & `world.rs:480-533` | **`MoveTracker { expected_seq: MoveSequence }` is stored inside `uo-ecsr`**, and `EcsrWorld::try_move_mobile` validates the UO wire sequence byte directly. This is a subtle wire-protocol leak into the ECSR layer: NPCs have no wire sequence, and sending `0x20` mid-session from `uo-world` resets ClassicUO's sequence to `0` without `uo-ecsr` knowing. | **Medium** | Move `MoveSequence` + `MovementThrottle` into `uo-world::SessionState`. Keep turn-without-step spatial logic inside `EcsrWorld::try_move_mobile(serial, dir, running)` returning a wire-free spatial outcome (`Moved { turned_only, snapshot } \| Blocked { pos, direction }`). |
| 2 | `crates/uo-world/src/lib.rs:529-564` | **Login world-entry ordering:** Currently sends `0x1B` → `0xBF(0x08)` → `0x20` → `0x55` (without `0x78` self-incoming). Works today because spawn is `Facet::Felucca` (Map 0) and players have no equipped items yet. On non-Felucca spawns, `0x1B` before `0xBF(0x08)` causes ClassicUO to load Map 0 then immediately destroy & reload the target facet; without `0x78(self, self)`, backpacks and `Layer::Mount` won't render. | **Medium** | When multi-facet spawn or equipment lands: send `0xBF(0x08)` before `0x1B` (or mirror ModernUO's `0x1B` → `0xBF(0x08)` → `0x20` → `0x78(self)` → `0x11` → `0x72` → `0x55` → `0xBF(0x08)`), and always reset session move sequence whenever `0x20` is emitted. |
| 3 | `crates/uo-world/src/lib.rs:767-773` | **`mobile_flags(&snapshot)` ignores observer `ClientVersion`** (currently only emits `0x40` WarMode) and **`handle_war_mode` (`:649-657`)** sends `0x72` to self without broadcasting `0x77` (`0x40` flag) to nearby observers. | **Low (now) / High (next)** | Pass `observer_version: ClientVersion` into `mobile_flags(snapshot, version)` as soon as `Poisoned`/`Flying`/`Hidden`/`Frozen` exist, emit `0x17` for SA+ poison, and broadcast `0x77` to AOI observers on war-mode toggle. |
| 4 | `crates/uo-types/src/lib.rs:242-315` | **`ClientVersion` capability helpers** currently cover `extended_supported_features()` (`6.0.14.2`), `new_character_list()` (`7.0.13.0`), and `container_grid_lines()` (`6.0.1.7`), but do not yet expose `stygian_abyss()` (`7.0.0.0`), `high_seas()` (`7.0.9.0`), `extended_status()` (`7.0.30.0`), `new_mobile_incoming()` (`7.0.33.1`), or `new_spellbook()` (`5.0.0a`). | **Low** | Add these `const fn` capability gates to `ClientVersion` (mirroring ModernUO's `ProtocolChanges.cs`) before implementing `0x78`, `0x11`, `0x24`, `0x25`/`0x3C`, `0x6E`/`0xE2`, or `0x17`. |
| 5 | `crates/uo-protocol/src/packets.rs` | **Core login/movement/speech/gump packets are clean and bug-free** (`0xA8` reversed IPv4 vs `0x8C` normal IPv4, `0xAD` `0xC0` 12-bit keywords + UTF-8 vs UTF-16BE, `0xAE` UTF-16BE, `0xDD` zlib gump). Future packets (`0x6E`/`0xE2`, `0x17`, `0x78`, `0x11`, `0xA1`–`0xA3`, `0x3A`, `0x08`/`0x25`/`0x3C`/`0x24`, `0x89`, `0x6C`, `0xC1`/`0xCC`) MUST encode the exact asymmetries documented in §1. | **Tracked** | Treat §1 of this RFC as the normative checklist for every new `ServerPacket`/`ClientPacket` added to `uo-protocol`. |
