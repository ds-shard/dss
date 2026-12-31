# RFC-0005: Lessons from POL Server for a Rhizomatic ECSR Shard

- **Status:** Accepted (2026-12-30)
- **Amended by:** [RFC-0016](0016-names-paperdolls-status.md) §4 (another mobile's hits are sent out of 25, not out of 1000), [RFC-0023](0023-combat-and-death.md) §6 (a corpse's `0x89` is sent before its `0x3C`), [RFC-0035](0035-spatial-grid-cells.md) (the spatial grid's cells are 16×16 tiles, not 64×64)
- **Owners:** `crates/uo-net`, `crates/uo-protocol`, `crates/uo-ecsr`, `crates/uo-world`
- **Related:** [RFC-0001](0001-ecsr-not-a-tree-architecture.md), [RFC-0002](0002-uo-network-protocol-quirks.md), [RFC-0004](0004-client-gameplay-wire-couplings.md)
- **Source Studied:** [`polserver/polserver`](https://github.com/polserver/polserver) (`pol-core/pol/`, `pol-core/plib/`)

> Accepted on 2026-12-30 as the study it is: what to adopt, adapt and replace, not a list of what is built. Where a later accepted RFC decides one of its points, that one holds: which clients are served and what the wire reference is ([RFC-0036](0036-clients-served.md) §1, [RFC-0042](0042-the-only-client-is-dss-client.md)), and what a creature's rule goes by, a `RuleKey` and not a prefab of its species ([RFC-0053](0053-a-name-is-only-text.md)).

## Context

**POL (Penultima Online)** has served Ultima Online shards for over 25 years and encodes an extraordinary amount of empirical wire-protocol, client-version, and shard-extensibility wisdom.
At the same time, POL's core world model is a classic C++ OOP class hierarchy (`ULWObject -> UObject -> Item / Character / UMulti`, plus `UContainer`, `ULockable`, `UCorpse`, `UWeapon`, `UArmor`, `UBoat`, `UHouse`) coupled to a global coarse-grained mutex (`Core::PolLock`) and the eScript bytecode VM.

`dss` intentionally takes a different structural foundation: a **Rhizomatic ECSR ("Not-a-Tree")** architecture in safe Rust (`#![forbid(unsafe_code)]`) backed by **Flecs v4** (`flecs_ecs`) and async `tokio` I/O ([RFC-0001](0001-ecsr-not-a-tree-architecture.md), [RFC-0002](0002-uo-network-protocol-quirks.md)).

This RFC records concrete mechanisms verified directly in `polserver/polserver`, separating:
1. **What to adopt** (battle-tested UO wire handling, client capability modeling, spatial bucket geometry, and hookable pipelines),
2. **What to adapt** (lazy multi-version packet broadcasting, anti-speedhack pacing, proxy support), and
3. **What to replace with rhizomatic ECSR** (OOP inheritance trees, `DynProps`/`CProp` workarounds, per-class method scripts, and global mutexes).

---

## 1. Network Architecture, Packet Hooks & Send Pipelines

### 1.1 Dual-Version `PacketRegistry` & Subcommand `PacketHookData`

- **POL mechanism:**
  - `pol-core/pol/network/msghandl.{h,cpp}` defines `PacketRegistry` with two handler tables: `PacketVersion::V1` (default) and `PacketVersion::V2` (redefined post-`6.0.1.7` wire layouts such as `0x08` DropItem: 14 vs 15 bytes), plus a dedicated sub-dispatcher for `0x12` extended commands.
  - `pol-core/pol/network/packethooks.{h,cpp}` layers bidirectional `uopacket.cfg` hooks (`PacketHookData`) over both incoming (`function`) and outgoing (`outgoing_function`) packets.
  - Crucially, `PacketHookData` understands **subcommand multiplexing** via `(sub_command_offset, sub_command_length ∈ {1, 2, 4})` and a `SubCommands` map (`std::map<u32, PacketHookData*>`), allowing shard code to intercept individual subcommands of `0xBF` (General Info), `0xD7` (AOS), and `0xF0` (Krrios/ClassicUO extensions) without hijacking the entire parent opcode.
  - Hook convention: returning `0` permits the packet (potentially mutated) to continue to `default_handler` / socket transmit; returning non-zero suppresses it. For variable-length outgoing packets, `CallOutgoingPacketExportedFunction` validates `encoded <= buflen && encoded >= 3` before transmitting, preventing malformed hook mutations from desyncing the client stream.
- **Decision for `dss`:**
  - **Adopt** version-aware packet framing/dispatch (anchored in `uo-types::packet_table` + `ClientCapabilities`) and **subcommand-aware bidirectional packet interception** in `uo-world` keyed by `(PacketId, Option<u16>)` with `Continue | Modified | Suppress` outcomes.
  - **Replace** POL's raw mutable byte-buffer `BPacket` eScript hooks and transmit-thread `PolLock` acquisition (`pol-core/pol/network/clientio.cpp:233`). In `dss`, interceptors operate on typed `uo-protocol` packets (or validated raw frames for custom extensions) strictly inside `uo-world` *before* handing `NetCommand::Send` to `uo-net`.

### 1.2 Decoupled Send Queue, Phase Allowlists & Proxy Protocol

- **POL mechanism:**
  - `pol-core/pol/network/clienttransmit.{h,cpp}` decouples game-tick packet production from blocking socket writes via `ClientTransmit` (`Clib::message_queue<TransmitData>`) drained by `ClientTransmitThread`. Because `Client` objects are raw pointers shared across I/O and game threads, POL guards queued transmits with `weak_ptr<Client>` and routes destruction back through `ClientTransmit::QueueDelete` to avoid UAF without holding `PolLock`.
  - `pol-core/pol/network/msgfiltr.{h,cpp}` enforces **protocol-phase packet allowlists** (`login_filter`, `game_filter`, `disconnected_filter`). In `pol-core/pol/network/clientthread.cpp:344-354`, disallowed opcodes during login are rejected *before* reading payload bytes, preventing pre-auth clients from triggering gameplay handlers or allocating large buffers.
  - `pol-core/pol/network/proxyprotocol.h` + `clientthread.cpp:530-645` natively parse **HAProxy PROXY Protocol v2** headers exclusively for connections originating from a configured `allowed_proxies` IPv4 CIDR allowlist, preserving the real client IP behind DDoS/relay proxies.
- **Decision for `dss`:**
  - **Keep & build on `uo-net`'s `tokio` channel boundary**: Rust ownership + bounded `mpsc` (`NetEvent`/`NetCommand`) + per-connection async read/write tasks already eliminate POL's `PolLock`, `weak_ptr`, `QueueDelete`, and manual `XmitBuffer` linked-list backpressure (`client.cpp:470-600`).
  - **Adopt** POL's `MessageTypeFilter` inside `uo-net::NetState` (`AwaitingSeed` -> `LoginPhase` allowlist `{0xEF, 0x80, 0xA0, 0xA4, 0xD9, 0xE1, 0xE4, 0x73, 0xF1}` -> `CharSelectPhase` `{0x00, 0x5D, 0x73, 0x83, 0x8D, 0x91, 0xBD, 0xF8}` -> `InGamePhase` rejecting login-only opcodes).
  - **Adopt (roadmap)** optional PROXY Protocol v2 parsing in `uo-net` gated strictly by a CIDR `allowed_proxies` list.

### 1.3 Pooled Builders & Lazy Multi-Version `PktSender` Broadcasting

- **POL mechanism:**
  - `pol-core/pol/network/packethelper.h` & `packets.h` wrap packet buffers in `PktHelper::PacketOut<T>` backed by per-opcode spinlocked free-lists (`MAX_PACKETS_INSTANCES = 100`), avoiding heap fragmentation under high broadcast volume.
  - `pol-core/pol/network/packetdefs.{h,cpp}` introduces the **`PktSender` lazy-build pattern** (`SendWorldItem`, `SendWorldMulti`, `AddItemContainerMsg`, `MobileAnimationMsg`, `SendDamagePkt`, `MoveChrPkt`). When broadcasting an event to N nearby clients running heterogeneous client versions:
    - Each `PktSender` builds the legacy wire buffer (`_p_old`) and modern wire buffer (`_p`) **lazily on first send** for that client era and reuses the encoded bytes for all subsequent recipients.
    - `MoveChrPkt::Send` (`packetdefs.cpp:542-551`) builds shared bytes `0..15` once and patches only the two viewer-relative trailing bytes at offset 15 (`flag1` + `hilite_color_idx` notoriety) per recipient!
- **Decision for `dss`:**
  - **Adopt** the lazy multi-version broadcast builder pattern in `uo-protocol` / `uo-world` (encoding at most once per active wire-era variant per broadcast into `Bytes` or a reusable scratch buffer, with viewer-specific overrides like notoriety patched only when needed).
  - **Replace** global spinlocked C++ raw-buffer pools with per-tick reusable `Vec<u8>` / `bytes::BytesMut` arenas in `uo-world` and `uo-net` (zero `unsafe`, zero cross-thread lock contention).

---

## 2. Client Capabilities, Handshake & Vital/Attribute Sync

### 2.1 Cascading `ClientTypeFlag` Bitmask

- **POL mechanism:**
  - `pol-core/pol/network/client.h:76-105` defines exact wire-format inflection versions (`4.0.0.0`, `4.0.7.0`, `5.0.0.0`, `5.0.2.0`, `6.0.1.7`, `6.0.14.2`, `UOKR`, `7.0.0.0`, `UOSA`, `7.0.9.0`, `7.0.13.0`, `7.0.30.0`, `7.0.33.1`).
  - `pol-core/pol/network/client.cpp:399-440` (`Client::setClientType`) uses a cascading fall-through `switch` to populate a single `u16 ClientType` bitmask so every hot-path encoder checks `(client->ClientType & CLIENTTYPE_7090)` in one instruction instead of comparing 4-tuples repeatedly.
- **Decision for `dss`:**
  - **Adopt** a typed `ClientCapabilities` bitflags struct in `uo-types` derived once from `ClientVersion` (from `0xEF`, `0xBD`, or `0xE1`/`0xFFFFFFFF`), exposing named predicates for every wire milestone (e.g., `has_grid_locs()`, `has_extended_0xb9()`, `has_sa_object_info()`, `has_hsa_packets()`, `has_new_0xa9()`, `has_extended_0x11()`, `has_new_0x78()`).

### 2.2 Seed Negotiation, KR `0xE3` & `0x8C` `auth_id` Collision Hazards

- **POL mechanism:**
  - `pol-core/pol/network/clientthread.cpp:503-526` inspects the first 4 bytes of a connection:
    - `0xFF 0xFF 0xFF 0xFF` -> UO:KR client; immediately transmits the 77-byte `0xE3` encryption response (`send_KR_encryption_response`, lines 854-935) and sets `CLIENTTYPE_UOKR` (client answers with `0xE4`).
    - First byte `0xEF` -> `>= 6.0.5.0` 21-byte `SeedExtended`; transitions to `RECV_STATE_CLIENTVERSION_WAIT`, extracts bytes `1..5` as the 4-byte seed, and dispatches `handle_ef_seed` (`miscmsg.cpp:616`).
    - Otherwise -> 4-byte raw seed; initializes crypto in `typeAuto` mode and waits for `0x80` or `0x91`.
  - `pol-core/pol/miscmsg.cpp:211-260` (`handle_client_version`, `0xBD`) and `client.cpp:328-360` (`itemizeclientversion`) handle legacy clients `< 6.0.5.0` whose patch level is a lowercase letter (`"5.0.6c"` -> patch `3`) rather than a fourth integer.
  - `pol-core/pol/login.cpp:290-303` (`select_server`, `0x8C`) embeds `0xFEFE0000 | client->ClientType` into `0x8C`'s 4-byte `new_key`, explicitly commenting that `0xFFFFFFFF` collides with UO:KR seed detection.
  - `pol-core/pol/crypt/cryptkey.h` & `cryptengine.cpp` enumerate six encryption eras (`CRYPT_NOCRYPT`, `OLD_BLOWFISH`, `1_25_36`, `BLOWFISH`, `BLOWFISH_TWOFISH`, `TWOFISH`), falling back safely to unencrypted when configured.
- **Decision for `dss`:**
  - **Adopt** `0xEF` + raw 4-byte seed + `0xBD` fallback (including legacy letter-patch parsing) and preserve `ClientCapabilities` across the `0x8C` -> `0x91` relay hop.
  - **Improve on POL's `auth_id` generation**: Do **not** pack `ClientType` into a predictable `0xFEFE0000 | flags` key (spoofable!). Instead, generate a cryptographically random `u32` relay token stored server-side (`auth_id -> PendingRelay { account, client_version, capabilities, expires_at }`) while **forbidding three wire-colliding values**:
    1. `0x0000_0000` (invalid/null seed),
    2. `0xFFFF_FFFF` (UO:KR `0xE3` trigger),
    3. Any value with top byte `0xEF` (`0xEF00_0000..=0xEFFF_FFFF`), which collides with `0xEF` `SeedExtended` whenever login and game listeners share one port.

### 2.3 Data-Driven Vitals/Attributes & Anti-HP-Snooping (`cliface.cpp`)

- **POL mechanism:**
  - `pol-core/pol/uoclient.h` (`UoClientGeneral`) maps abstract server vitals/attributes (`hits`, `mana`, `stamina`, `strength`, `dexterity`, `intelligence`, `maxskills`) to UO wire packets.
  - `pol-core/pol/network/cliface.{h,cpp}` installs `ClientVitalUpdaters` (`my_vital_changed`, `others_vital_changed`) and `ClientAttributeUpdaters`. Crucially:
    - To the mobile's **own client**, `send_uo_hits` (`0xA1`) and `send_full_statmsg` (`0x11`) send exact `current` / `maximum` values.
    - To **all other clients**, `send_fake_hits` (`cliface.cpp:74-81`) and `send_short_statmsg` (`statmsg.cpp:251-271`) normalize HP to a **1000-basis ratio** (`max = 1000`, `cur = current * 1000 / max`) to prevent HP snooping!
- **Decision for `dss`:**
  - **Adopt** the 1000-basis normalized HP rule for non-self `0xA1` and short `0x11` packets.
  - **Replace** POL's virtual `ClientInterface` callback arrays with **Flecs `OnSet` observers** on `Vitals`, `Stats`, and `Skills` components (recording dirty entity/field notifications for the end-of-tick replication pass in `uo-world`).

> Amended by [RFC-0016](0016-names-paperdolls-status.md) §4: the shard sends another mobile's hits out of 25, as ModernUO does, not out of 1000. It hides the real hits the same way.

---

## 3. Wire Quirks & Non-Network Gameplay Couplings Verified in POL

Every entry below was verified directly in `polserver/polserver` and captures subtle protocol or gameplay invariants that break real UO clients if overlooked:

| Area | Wire Packets | POL Source | Exact Quirk / Gameplay Coupling | `dss` Rule |
| :--- | :--- | :--- | :--- | :--- |
| **Walk Reject & Hop Guard** | `0x02`, `0x21`, `0x22`, `0x33` | `pol/movement.cpp:128-216`, `pol/network/client.cpp:626-672` | On `0x21` reject, server resets `movementsequence = 0`. Subsequent incoming `0x02` packets with `movenum != 0` MUST be **silently dropped** (not re-rejected) to stop client-hopping loops. On accept, sequence wraps `255 -> 1` (skipping `0`). POL brackets `0x22` + `0x77` + newly-in-range spawns inside `0x33 0x01` (Pause) / `0x33 0x00` (Restart). | Implement silent-drop-until-seq-0 after `0x21` in `uo-world` session movement state (per [RFC-0004](0004-client-gameplay-wire-couplings.md), keeping wire sequence state out of `uo-ecsr`); support optional `0x33` bracketing on large spawn bursts. |
| **Speedhack Throttling & Movement Cost** | `0x02` | `pol/network/client.cpp:676-718`, `pol/movement.cpp:188-203`, `pol/movecost.h` | Instead of hard-rejecting jittery `0x02` packets, POL sums expected delays (`footwalk`, `footrun`, `mountwalk`, `mountrun`; pure facing turns use fast `mountrundelay`), allows an asynchronous error margin (`PKTIN_02_ASYNCHRONOUS`), and **queues** early `0x02` frames in `movementqueue` (disconnecting only if `> 100` queued) to replay smoothly. Separately, `MovementCost` scales stamina drain by carry-weight percentage (0–200%+). Walking `> 3` tiles away auto-cancels active trades. | Model movement cooldowns & carry-weight stamina drain as ECSR systems/components (`MovePacer`, `Encumbrance`, `(TradingWith, Other)` observer), with per-session bounded `0x02` jitter queueing in `uo-world`. |
| **Update Range Ordering** | `0xC8` | `pol/network/client.cpp:756-776` | Server MUST transmit `0xC8` (new visual range) **before** sending objects in the newly expanded ring; otherwise the client silently discards objects beyond its old range. | Always flush `0xC8` ahead of AOI enter packets. |
| **HSA Boat AOI Suppression** | `0xF6`, `0x78`, `0xF3` | `pol/movement.cpp:67-110` | For `CLIENTTYPE_7090+`, smooth boat movement (`0xF6`) moves objects aboard the boat client-side; `send_objects_newly_inrange_on_boat` skips entities supported by that boat multi and the boat itself. | Tag boat-supported entities via `(SupportedBy, MultiEntity)` relationship so AOI broadcasts exclude them on `0xF6` moves. |
| **Animations** | `0x6E` vs `0xE2` | `pol/network/packetdefs.cpp:259-340` | `< 7.0.9.0` uses 14-byte `0x6E` (`action`, `framecount`, `repeat`, `backward`, `repeat_flag`, `delay`); `>= 7.0.9.0` (`CLIENTTYPE_7090`) uses 10-byte `0xE2` (`serial`, `anim`, `action`, `subaction`). | Dual-encode via `ClientCapabilities::has_hsa_packets()` using lazy broadcast builder. |
| **Feature Flags & Char List** | `0xB9`, `0xA9` | `pol/login.cpp:305-363`, `pol/ufunc.cpp:2072-2083` | `0xB9` MUST be sent **before** `0xA9` (3 bytes `< 6.0.14.2`, 5 bytes `>= 6.0.14.2`). `0xA9` MUST declare `char_count >= 5` (padding empty slots with 60 zero bytes). For `>= 7.0.13.0` (`CLIENTTYPE_70130`), each starting city has 32-byte city + 32-byte desc + 6×4-byte BE ints `(x, y, z, mapid, cliloc_desc, 0)` vs legacy 31+31 bytes. | Enforce `0xB9` before `0xA9`, minimum 5 slots, and exact `>= 7.0.13.0` city record layout in `uo-protocol`. |
| **Speech, Clilocs & AFK Filtering** | `0x1C`, `0xAE`, `0xC1`, `0xCC`, `0x73`, `0xD6` | `pol/speech.cpp:47-120`, `pol/clfunc.cpp:20-120`, `pol/network/clientthread.cpp:671-691` | **Mixed UTF-16 endianness:** `0xAE` text and `0xCC` cliloc-affix args are **Big-Endian UTF-16**, while **`0xC1` cliloc args are Little-Endian UTF-16** (`ctLEu16`); `0x1C` text, `0xCC` affix, and all 30-byte names are CP1252/Latin-1. Speech clamps hue to `2..=1001`, unhides hidden speakers, and scrambles dead speakers to "OoOOo" for living listeners. Keepalive/passive packets (`0x73`, `0x09`, `0xD6`, `0xBF:0x24` SESPAM) must NOT reset the idle/AFK timer. | Keep endianness explicit per packet type in `uo-protocol`; implement speech hooks (unhide, ghost filter) via ECSR tags (`HiddenTag`, `DeadTag`); track `last_packet_at` separately from `last_activity_at` in `uo-net`/`uo-world`. |
| **Mobile Incoming & World Items** | `0x78`, `0x77`, `0x1A`, `0xF3`, `0x17`, `0xDC` | `pol/ufunc.cpp:212-287`, `pol/network/packetdefs.cpp:17-160` | In `0x78` (`MobileIncoming`), clients `>= 7.0.33.1` (`CLIENTTYPE_70331`) unconditionally read 2-byte `color` per equipped item with **no** `0x8000` graphic flag; `< 7.0.33.1` reads `color` only if `graphic & 0x8000 != 0`. Omit `LAYER_FACE` for non-KR clients. Send AOS object revision (`0xDC`/`0xBF:0x10`) **after** `0x78` so the client already knows the item serials; send `0x17` health-bar color for poisoned/invul on KR+ clients. World items use `0x1A` (`< 7.0.0.0`, requires `0x8000_0000 \| serial` for piles and `0x4000 \| graphic` for multis) vs `0xF3` (24 bytes `7.0.0.0..7.0.9.0`, 26 bytes `>= 7.0.9.0`). | Support both `0x78` equipment encodings and `0xF3` 24/26-byte layouts via `ClientCapabilities`; always emit `0xDC` after entity spawn packets. |
| **Container Grid Index & Corpse Ordering** | `0x08`, `0x25`, `0x3C`, `0x89` | `pol/network/packetdefs.cpp:174-224`, `pol/ufunc.cpp:531-620` | At `>= 6.0.1.7` (`CLIENTTYPE_6017`), a 1-byte `grid_index` (`slot_index`) is inserted immediately before `container_serial` in `0x25` (20 -> 21 bytes), `0x3C` (19 -> 20 bytes/item), and `0x08` (14 -> 15 bytes). **Corpse ordering:** `send_corpse` MUST send `0x3C` (equipped item descriptions) **before** `0x89` (corpse layer->serial mapping) so the client knows the items (hair/beard/armor) before binding them to corpse layers. | Emit `grid_index` conditionally on `has_grid_locs()`; guarantee `0x3C` precedes `0x89` on corpse spawn. |
| **Status Bar Versions & Stat Locks** | `0x11`, `0xBF:0x19` | `pol/statmsg.cpp:30-248` | `0x11` `type` byte selects progressive payloads: `0` (short/other mobile, 1000-basis HP), `1` (base), `4` (AOS resists/luck/damage), `5` (ML `max_weight` + `race`, requires `CLIENTTYPE_5000`), `6` (`>= 7.0.30.0` classic extended combat caps & HCI/DCI/SSI/DI/LRC/SDI/FCR/FC/LMC). Pair with `0xBF:0x19` (`XX SS DD II` packed stat locks) for `major >= 3`. | Encode `0x11` progressively based on `ClientCapabilities` + shard expansion profile. |
| **Gumps & Refresh Divergence** | `0xB0`, `0xDD`, `0xBF:0x04` | `pol/module/uomod2.cpp:1113-1138` | Clients `>= 5.0.0.0` / KR / SA accept zlib-compressed `0xDD` instead of uncompressed `0xB0`. **Client divergence:** resending a gump with the same `gumpid` refreshes in-place in ClassicUO, whereas the official OSI client opens a duplicate window. | Prefer `0xDD` when `has_compressed_gumps()`; always send `0xBF:0x04` (`CloseGump`) before re-opening an existing `gumpid` for cross-client consistency. |

> Two rules in this table were decided otherwise. A corpse's `0x89` is sent before its `0x3C`, the order ModernUO uses ([RFC-0023](0023-combat-and-death.md) §6), and another mobile's `0x11` carries hits out of 25, not 1000 ([RFC-0016](0016-names-paperdolls-status.md) §4).

---

## 4. Spatial Partitioning & AOI: POL's `ZoneGrid` vs Rhizomatic Flecs v4

### 4.1 How POL Does It

- `pol-core/plib/realmdescriptor.h:21-22`: `WGRID_SIZE = 64`, `WGRID_SHIFT = 6` (separate from `ZONE_SIZE = 4` in `pol-core/pol/zone.h` used for map region/decay buckets).
- `pol-core/pol/realms/realm.h:197,277-284`: Each `Realm` owns a 2D `Zone** zone` grid (`zone[y >> 6][x >> 6]`).
- `pol-core/pol/zone.h:35-41`: Each `Zone` holds **four hardcoded OOP pointer vectors**: `characters`, `npcs`, `items`, `multis`.
- `pol-core/pol/uworld.h:70-260`: `WorldIterator<MobileFilter | PlayerFilter | OnlinePlayerFilter | NPCFilter | ItemFilter | MultiFilter>` computes the bounding box of intersecting `64×64` cells (`CoordsArea`), visits only those 1–4 cells for a typical 18–24 tile visual range, and runs an exact range predicate per candidate.
- `pol-core/pol/realms/realm.h:67-69`: **Shadow Realms** (`is_shadowrealm`, `baserealm`) reuse static map/tile files (`_mapserver`, `_staticserver`) while maintaining completely isolated dynamic `Zone**` entity grids.

### 4.2 Why Not Copy POL's `Zone` Struct Directly into `uo-ecsr`?

1. **OOP bucket lock-in:** Hardcoding `characters`, `npcs`, `items`, and `multis` vectors forces every world object into exactly one of four mutually exclusive classes. A rhizomatic RPG may have a **walking golem house** (`MobileTag + MultiTag + ContainerCapacity`) or a **sentient talking sword on the ground** (`ItemTag + SpeechCapable`).
2. **Manual synchronization bugs:** POL requires callers to invoke `SetCharacterWorldPosition`, `MoveCharacterWorldPosition`, `MoveItemWorldPosition`, `move_multi_in_world`, etc. Missing one call silently desyncs AOI (which is why POL has `check_single_zone_item_integrity`).

### 4.3 Evaluating ECSR Spatial Designs in Flecs v4

```mermaid
flowchart LR
    P["Entity sets Position / (InFacet, FacetEntity)"] --> Obs["Flecs OnSet / OnRemove Observer"]
    Obs --> Grid["SpatialGrid (FacetId, x >> 6, y >> 6) -> Vec<EntityId>"]
    Query["AOI Query (center, range, Flecs predicate)"] --> Grid
    Grid --> Filter["Filter 1..4 cells by Position + any Flecs Component/Tag/Relation"]
```

We evaluated two Flecs-native designs against POL's `64×64` (`shift = 6`) geometry:

1. **Option A — Flecs Observer-Maintained `SpatialGrid` inside `EcsrWorld` (Recommended):**
   - `EcsrWorld` stores a `HashMap<(FacetId, u16, u16), Vec<EntityId>>` partitioned at `64×64` tiles (`x >> 6`, `y >> 6`), mirroring POL's `WGRID_SHIFT = 6`.
   - Flecs `OnSet` / `OnRemove` observers on `Position` and `(InFacet, _)` update cell membership **automatically** whenever *any* entity spawns, moves, teleports, enters a container (losing `Position`), or despawns — eliminating POL's manual `Move*WorldPosition` drift.
   - **Zero archetype churn** on movement, **zero OOP type buckets** (any spatial entity is indexed uniformly), and AOI queries (`entities_in_range`, `mobiles_in_range`) visit only 1–4 cells and test any arbitrary Flecs component/tag/relationship predicate (`MobileTag`, `OnlineSession`, `VisibleTo`, etc.).
   - **Shadow realms / instances** fall out naturally: spawn a new `FacetEntity` with `MapAssetsRef(FeluccaMapId)` and assign `(InFacet, InstanceFacetEntity)`.
2. **Option B — Pure Flecs `(InZone, ZoneEntity)` Exclusive Relationship:**
   - Models every `64×64` cell as a Flecs entity and attaches `(InZone, cell_entity)` (`Exclusive`).
   - Pros: Pure Flecs query algebra (`(InZone, cell) + MobileTag`) with zero auxiliary index.
   - Cons: A `7168×4096` Felucca facet has `112 × 64 = 7,168` zone entities per facet, creating thousands of distinct Flecs relation archetypes/tables (fragmenting component iteration across the whole world!) and requiring 4–9 separate Flecs table queries per AOI check.

**Decision:** Adopt **Option A** — POL's proven `64×64` (`WGRID_SHIFT = 6`) bucket geometry and `InRange` / `InMaxVisualRange` query semantics, implemented as an **observer-driven `SpatialGrid` inside `uo-ecsr`** keyed by `(FacetEntity, cx, cy)` with `(InFacet, FacetEntity)` remaining the authoritative Flecs relationship.

> Amended by [RFC-0035](0035-spatial-grid-cells.md): the `SpatialGrid` in `uo-ecsr` has 16×16 cells (`CELL_SIZE`), keyed by `(facet, cx, cy)` in a `BTreeMap`, not POL's 64×64. It is kept in sync through one choke point (`sync_grid`); [RFC-0033](0033-rafdonia-labyrinth-vertical-slice.md) §4.2 plans the observers this section describes.

---

## 5. Extensibility & Data-Driven Shard Rules: POL vs Rhizomatic ECSR

POL achieved extraordinary longevity because shards could customize almost everything without forking the C++ core. Studying *how* POL achieved this reveals why Flecs v4 ECSR is a natural evolution of POL's own hard-won lessons:

### 5.1 POL's Four Extensibility Pillars — and What They Reveal

1. **`DynamicPropsHolder` (`pol-core/pol/dynproperties.h`)**:
   - POL discovered that adding optional RPG fields (elemental resists, caps, HCI/DCI/LRC mods, timers) directly to `UObject` / `Item` bloated memory for millions of static items.
   - Their solution: a `unique_ptr<DynProps>` on `UObject` holding a `std::bitset<128>` presence mask, a sparse `vector<PropHolder<std::variant<...>>>` for small values (`<= 8` bytes), and a lazy `std::any` container for large values.
   - **Insight:** POL literally reinvented a **sparse ECS component store** inside an OOP base class!
2. **`PropertyList` / `CProp` (`pol-core/pol/proplist.h`)**:
   - Arbitrary string-keyed serialized properties (`GetObjProperty` / `SetObjProperty`) attached to any `UObject`, enabling shard-specific mechanics without recompiling C++.
3. **`OBJ_FLAGS` (`pol-core/pol/uobject.h:122-136`)**:
   - A single `u16` bitfield awkwardly mixing universal flags (`DIRTY`), item flags (`NEWBIE`, `INSURED`, `CURSED`), lockable flags (`LOCKED`), and corpse-specific flags (`CONTENT_TO_GRAVE`) on the base `UObject` class.
4. **`SystemHooks` (`pol-core/pol/syshook.h`)**:
   - 18 global gameplay hooks (`check_skill_hook`, `attack_hook`, `hitmiss_hook`, `ouch_hook`, `can_die`, `warmode_change`, `can_trade`, etc.) **plus 20 separate per-class `*_method_script` dispatchers** (`uobject`, `item`, `equipment`, `lockable`, `map`, `multi`, `armor`, `weapon`, `door`, `container`, `boat`, `house`, `spellbook`, `corpse`, `npc`, `character`, `client`, `account`, `party`, `guild`).
   - That 20-class list is the exact tax of an OOP tree: behavior dispatch is welded to inheritance rank.

### 5.2 Mapping POL's Extensibility onto `dss`'s Flecs v4 ECSR

| POL Mechanism | POL Limitation | Rhizomatic ECSR Replacement in `dss` |
| :--- | :--- | :--- |
| `DynamicPropsHolder` (`dynproperties.h`) | 128-prop bitset cap, per-object heap indirection, linear scan of sparse vector | **Native Flecs Components & Sparse Storage**: zero memory on entities without the component, cache-friendly column iteration, unlimited types |
| `OBJ_FLAGS` (`uobject.h`) | Leaks subclass flags (`CONTENT_TO_GRAVE`, `LOCKED`) onto base `UObject` | **Zero-size Flecs Tags** (`NewbieTag`, `InsuredTag`, `CursedTag`, `LockedTag`, `CorpseTag`) composable on *any* entity |
| `PropertyList` (`CProp`) | Untyped string-packed serialization for *all* custom state | **Typed Flecs Components** for shard mechanics + optional `DynamicProps` (`BTreeMap<String, PropValue>`) component only for ad-hoc runtime/script metadata |
| `itemdesc.cfg` / `npcdesc.cfg` templates | Hardcoded `ItemDesc` / `NpcTemplate` C++ classes | **Flecs Prefabs (`(flecs::IsA, PrefabEntity)`)** loaded from data files (TOML/RON/JSON); instances inherit defaults and override only deltas |
| `syshook.cfg` + 20 `*_method_script` hooks | Hardcoded hook list + OOP class-tree dispatch | **Flecs Pipeline Phases & Observers (`OnAdd`/`OnSet`/`OnRemove`)** + relationship-driven dispatch (e.g., combat/trade/decay systems query components + `(HostileTo, _)` / `(TradingWith, _)` rather than checking C++ subclasses) |
| `uopacket.cfg` (`PacketHookData`) | Raw mutable byte buffers + `PolLock` in transmit thread | **Typed Packet Interceptor Pipeline** in `uo-world` keyed by `(PacketId, Option<u16>)` |

---

## 6. Summary Matrix: Adopt vs. Adapt vs. Replace

| Category | Adopt Directly | Adapt for Rust + Async | Replace with Rhizomatic ECSR |
| :--- | :--- | :--- | :--- |
| **Wire & Net** | `MessageTypeFilter` phase allowlists; `0xEF`/`0xBD`/KR `0xE3` version & seed handling; `0x02`/`0x21`/`0x22` hop-guard; `0xC8` and `0x3C`->`0x89` ordering; `0xC1` LE vs `0xCC`/`0xAE` BE UTF-16; 1000-basis anti-HP-snooping; `0xB9`->`0xA9` (>=5 slots); `0x78` `7.0.33.1` split; `0xBF:0x04` before gump refresh | Lazy multi-version `PktSender` broadcast caching (`Bytes`/scratch buffers); `ClientCapabilities` bitflags; accumulative `0x02` speedhack jitter queue; optional PROXY v2 (`allowed_proxies`); secure random `auth_id` avoiding `0`, `0xFFFFFFFF`, and `0xEF______` | Global `PolLock`; per-client OS threads; `ClientTransmit::QueueDelete` + `weak_ptr` lifetime hacks; eScript `BPacket` mutation on transmit thread |
| **World & AOI** | `64×64` (`WGRID_SHIFT = 6`) spatial cell geometry; `InRange` / `InMaxVisualRange` query API; shadow-realm static-map sharing | Observer-maintained `SpatialGrid` inside `EcsrWorld` indexed by `(FacetEntity, cx, cy)` | 4 hardcoded OOP vectors per `Zone` (`characters`, `npcs`, `items`, `multis`); manual `Move*WorldPosition` bookkeeping |
| **Extensibility** | Core/rules separation; subcommand-aware packet interception (`0xBF`, `0xD7`, `0xF0`) | Typed `(PacketId, Option<u16>)` interceptor pipeline in `uo-world` | `UObject` inheritance tree; `DynProps` `bitset<128>`/`std::any`; `OBJ_FLAGS` grab-bag; 20 per-class `*_method_script` dispatchers; `ClientInterface` virtual tables |

> Three entries under *Adopt Directly* were decided otherwise: the `0x3C`→`0x89` order, the 1000-basis hits and the 64×64 cells. See the notes under §2.3, §3 and §4.3.

---

## 7. Actionable Follow-Ups for `dss`

1. **`uo-types`**: Add `ClientCapabilities` bitflags matching POL's `ClientTypeFlag` milestones (from `4.0.0.0` through `7.0.33.1`), plus legacy letter-patch parsing in `ClientVersion::parse`.
2. **`uo-net`**: Enforce `MessageTypeFilter` phase allowlists in `NetState` before reading packet payloads; separate `last_packet_at` from `last_activity_at` (excluding `0x73`, `0x09`, `0xD6`, `0xBF:0x24`).
3. **`uo-protocol`**:
   - Guard `0x8C` `auth_id` generation against `0x0000_0000`, `0xFFFF_FFFF`, and `0xEFxx_xxxx`.
   - Ensure `0xA9` pads to `>= 5` character slots and supports the `>= 7.0.13.0` 32+32+24-byte city record.
   - Implement lazy multi-version broadcast builders when adding `0x1A`/`0xF3`, `0x6E`/`0xE2`, `0x25`/`0x3C`, `0x78`, `0x11`, and `0xB0`/`0xDD`.
4. **`uo-ecsr`**:
   - ~~Replace linear `mobiles_in_range` with an observer-maintained `64×64` (`shift = 6`) `SpatialGrid` keyed by `(FacetEntity, cx, cy)` that works uniformly for any entity with `Position`.~~ The grid exists (#4), with 16×16 cells ([RFC-0035](0035-spatial-grid-cells.md)).
5. **`uo-world`**:
   - ~~Add silent-drop-until-seq-0 after `0x21` reject and per-session `0x02` speedhack jitter pacing in `SessionState` (aligned with [RFC-0004](0004-client-gameplay-wire-couplings.md)).~~ Done (#576): `crates/uo-world/src/pace.rs`.
   - Add a typed bidirectional packet interceptor registry keyed by `(PacketId, Option<u16>)` for shard rules/plugins.
   - Add Flecs `OnSet` dirty-component sync (enforcing normalized hits for non-self viewers: out of 25, not 1000, [RFC-0016](0016-names-paperdolls-status.md) §4).
