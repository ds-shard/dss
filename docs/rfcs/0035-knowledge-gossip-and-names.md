# RFC-0035: Knowledge, Gossip, Witnessed Crime and Names You Learn

- **Status:** Proposed (2026-12-19)
- **Owner:** `uo-ecsr` (knowledge relations, deeds), `uo-world` (the identity label, the witness pass, the gossip planner, per-viewer names in packets), `uo-db` (storage and new `CommandKind`s)
- **Depends on:** [RFC-0006](0006-design-pillars.md) pillars B2 and B5, [RFC-0008](0008-op-log-ledger.md) (logged commands), [RFC-0016](0016-names-paperdolls-status.md) (names), [RFC-0018](0018-minds-off-the-tick.md) §6 (dense relations), [RFC-0027](0027-notoriety-and-guards.md) (crimes, guards)
- **Amends, when built:** RFC-0016 §2 and §3 (names become per viewer), RFC-0027 §6 and its follow-up "NPCs in town who call the guards themselves"
- **Design:** what this means in play lives in [the social world](../design/social-world.md) §6
- **Origin:** Owner's request (2026-12-19)

## Context

Today the shard knows everything for everyone:

1. **Names are global truth.** RFC-0016 sends a mobile's real name to anyone who clicks it, opens its paperdoll or reads its status bar. Two players who have never met see each other's names at once.
2. **Crimes are known everywhere at once.** RFC-0027 makes a criminal gray to the whole shard, and a murder count is raised by the victim's report. Nobody has to see the crime.
3. **`Knows` is a bare tag.** `(Knows, target)` is already a `DontFragment` relation in `uo-ecsr`, but it carries no data: not a name, not how it was learned, not how well.

The owner wants the opposite. A stranger is *unknown* until they introduce themselves or until you learn their name over time. What you can see right away, such as race, stays easy to read. A murder done in front of townsfolk becomes known, and the knowledge spreads as gossip from mouth to mouth, losing detail along the way.

The three wishes share one base: **what one entity knows about another, and how it learned it.** So this RFC builds one knowledge system, and names, gossip and witnessed crime are three uses of it.

## Decision

### 1. Knowledge is relations held by the knower, and it holds perceptions, not truth

Everything someone knows is a pair on the knower (pillar B2), stored `DontFragment` as RFC-0018 §6 decides for many-target relations:

| Pair | Data | Means |
| :--- | :--- | :--- |
| `(Knows, person)` | `Acquaintance { familiarity, known_name, source, since_tick }` | I have met this person; maybe I know a name for them |
| `(AwareOf, deed)` | `Awareness { source, hops, doer_seen, clarity, since_tick }` | I know this deed happened, and what I believe about who did it |

- `Knows` gains data. Before the change, the snapshot and fact code is checked against a data-carrying `DontFragment` pair, as RFC-0018 §6 requires.
- `known_name` is **the name the knower was given**, not the true name. A false name given in an introduction is believed. Lying is a feature.
- `source` is one of `Introduced`, `Overheard { speaker }`, `Told { by }`, `Group` (party or guild), `Witnessed`, `Found` and `Nickname`. The causal record answers "how do I know this?" (pillar B5).
- **A deed is an entity**: `Deed { kind, tick, place }` with `(DoneBy, doer)` and `(DoneTo, victim)`. Kinds start with RFC-0027's crimes (an assault on an innocent, a murder, looting an innocent's corpse). The deed's pairs hold the truth, for the op-log, chroniclers and staff. A knower's `Awareness` holds only what it perceived or was told.

### 2. Descriptors: what anyone can see

A **descriptor** is computed from visible state alone. It is never stored:

- **species or race and sex**, from the body (`um elfo`, `uma humana`, `um orc`);
- **one or two salient worn items** by layer order (cloak or robe, then armor, then hat), with their colour words (`de manto azul`, `de armadura de placas`);
- **masked**, when a worn item has the `CoversFace` trait (masks, closed helms, deep hoods). It replaces the item words: `um elfo mascarado`.

The descriptor is short on purpose: it must fit a name label above a head. Words come from a string table per language.

### 3. One label function decides every name a viewer receives

`Identity::label(world, viewer, target)` follows RFC-0027's per-viewer pattern, in this order:

1. **Oneself:** the true name.
2. **Staff:** the true name, with the known name in brackets if the two differ.
3. **A covered face:** the descriptor (`um elfo mascarado`), *even if the viewer knows the person*. A mask defeats recognition.
4. **Known:** the `known_name` from `(Knows, target)`.
5. **A public role:** a vendor, guard or banker reads as its role (`o ferreiro`) until its name is known. A creature reads as its species, which is already its name.
6. **Anyone else:** "unknown" plus the descriptor, `Elfo desconhecido` / `an unknown elf`. When familiarity has crossed the recognition threshold (§4), the descriptor is the one remembered from the first meeting, so a change of clothes does not turn a familiar face back into a stranger.

The name's colour stays the notoriety colour of RFC-0027. Colour and name are independent: you can see that someone is a murderer without knowing who they are.

**Every packet that carries a mobile's name** uses the label: the click label (`0x09` → `0xAE`), the speaker name in speech (`0x1C` / `0xAE` headers; overheard strangers appear in the journal as `Elfo desconhecido: …`), the status bar (`0x11`), the paperdoll (`0x88`), the all-names request (`0x98`), object property tooltips (`0xD6`) once they exist, and corpse names (`corpo de um elfo desconhecido`). When a label changes, the shard re-sends the name-carrying packets that the client caches. Which packets ClassicUO caches names from is checked by `wire-verifier` before phase 1 lands. Speech becomes one packet build per listener for the name field. RFC-0022's `town` scenario measures that cost.

### 4. Learning names

- **Introducing yourself by speech.** A said (not whispered) line that matches an introduction pattern teaches the name to everyone who hears it, with `source: Introduced`. Patterns are kept in a table per language (`me chamo X`, `meu nome é X`, `pode me chamar de X`, `my name is X`). The name can be anything, true or false.
- **Introducing yourself by menu.** A context-menu entry `Apresentar-se` (`0xBF` subcommands `0x13` / `0x15`) teaches your true character name to one target. It works for players who prefer not to type, and for languages without patterns yet.
- **Groups.** Joining a party or guild introduces you to every member (`source: Group`).
- **Overhearing.** When an NPC who knows you speaks your name aloud ("Bem-vindo de volta, X"), every player who hears it learns `X` (`source: Overheard`). This is how names spread *over time* without anyone being asked.
- **Familiarity.** Every gossip cadence (§6), pairs that are in each other's view accrue familiarity, using the visibility trackers the shard already keeps. Only players and minds of tier `Notable` and above accrue individually. Past a first threshold the face is *recognized* (§3, step 6). NPC merchants who reach a second threshold with a regular customer ask their name and learn the true one, and then greet them by it, which feeds overhearing.
- **Nicknames.** A player may give anyone a private nickname (`source: Nickname`). A later real introduction replaces it unless the player pinned it.

Known names never decay in the first version. Familiarity does, slowly, while two people do not meet.

### 5. Witnessing a deed

When a deed happens, a **witness pass** runs once, at the tick of the deed. It picks every mobile within perception range (`WITNESS_RANGE`, 12 tiles to start) that is alive, not asleep and not the doer, and that has line of sight to the doer or the victim (`uo-data` 3D LOS). Each witness becomes aware with `source: Witnessed`, and `doer_seen` is **the label the witness had for the doer at that moment** (§3): a name if known, a descriptor if not, `um vulto mascarado` if the doer was masked, and no doer at all if the doer was `Hidden`.

- A surviving victim is a witness. A ghost knows its killer.
- **A deed with no witness is still a deed.** It exists in the world and the op-log, but nobody knows it until someone finds its trace: whoever first sees the victim's corpse becomes aware with `source: Found` and no doer.
- **Witnesses react through existing paths.** Townsfolk in a guarded area call the guards on a doer they can still identify. This is RFC-0027's follow-up, built here. Witnesses flee or fight by their temper. A witness with a mind (RFC-0018) gets a wake reason `WitnessedDeed`.

### 6. Gossip spreads by rules, never by models

A **gossip planner** in `uo-world` runs on a cadence (`GOSSIP_TICKS`, 10 seconds of game time to start). It looks only at pairs of mobiles that are within talk range, idle, and related, meaning `(Knows, …)` either way or a shared collective. Inside social places (a region tag: tavern, market, well, temple) it looks at all pairs. For each such pair:

- the teller picks its most **salient** deed that the listener does not know, where salience = kind weight × freshness × closeness to the listener (a murder of the listener's friend beats a looting far away);
- the deed passes with a chance that rises with salience and with the teller's opinion of the listener;
- a passed deed is a logged `GameCommand::Tell { teller, listener, deed }`, which sets `(AwareOf, deed)` on the listener with `source: Told { by: teller }` and `hops + 1`.

**Details blur with each hop.** A name survives retelling ("foi o X!"). A descriptor loses its item words first and keeps race and sex: `um elfo de manto azul` → `um elfo`. `clarity` falls with hops, and listeners trust a low-clarity rumour less.

**Collectives hold the common knowledge.** Giving a pair to every `Common` villager would explode the pair count, so a collective (village, guild, garrison) holds `(AwareOf, deed)` with a `spread` share. A `Common` or `Inert` member counts as aware when a hash of (member, deed) falls under the share, which is deterministic and needs no storage. Tells inside a collective raise its share. Travelling merchants and shared members leak deeds between collectives. Town criers and chroniclers (RFC-0018 §7) raise a town's share at once for the most salient deeds.

**Forgetting bounds the world.** Salience decays with time and hops. Below a floor, a deed stops spreading. Later, an individual `Awareness` that is not `Witnessed` is removed by a logged `Forget`. A deed entity that nobody knows any more, and that is older than its kind's memory, is despawned. The op-log still keeps it forever (pillar B3).

**Players gossip too.** Saying the keyword `novidades` / `news` to an NPC makes it tell its most salient deed aloud, as a sentence from templates ("Dizem que um elfo mascarado matou o ferreiro perto do poço"). A player can **accuse** someone through the context menu. The NPC becomes aware with `source: Told { by: player }`, weighted by its opinion of the player, so false accusations are possible and cost reputation when they fail.

### 7. What knowledge changes

Awareness only matters where it changes behaviour:

- **Guards:** a guard or townsfolk who is aware of a fresh crime and **recognizes** the doer calls the guards on them. Recognizing means the doer's current label for them matches `doer_seen`: by name, or by descriptor while the doer still looks the same. Changing clothes defeats a descriptor; a mask defeats a name.
- **Vendors** refuse to trade with a doer they are aware of and recognize (`Não vendo para assassinos`).
- **Opinion:** the opinion of everyone aware of a deed against them, or against their friends, drops toward the doer.
- **Revenge:** the victim's collective and close relations get a wake reason, so their minds can plan.
- **Notoriety colours stay as RFC-0027 defines them** in this RFC. Making the colours depend on knowledge too ("red only to those who know") is an open question for the owner, because it departs from basic UO.

### 8. Scale

At the target (100 players, 1,100 mobiles): about 100 players × about 200 acquaintances is 20,000 `Knows` pairs. Individual awareness belongs only to witnesses, players and `Notable`-and-above minds; the rest is collective shares. With forgetting, this stays in the tens of thousands of `DontFragment` pairs, which RFC-0018 §6 measured as cheap. The witness pass runs once per deed. The gossip planner's work is proportional to the related pairs within talk range, never to the world.

## Invariants

1. **Every name a client receives for another mobile is `Identity::label` for that viewer.** No packet carries a true name to a viewer who has not learned it, except to staff.
2. **Knowledge changes only through logged commands** (`Introduce`, `Tell`, `Witness`, `Forget`, `SetNickname`). Planners decide; commands carry the result, as in RFC-0027. Replay re-runs the commands, never the dice.
3. **Knowledge holds perceptions.** A knower never holds the true doer or the true name unless it perceived it or was told it.
4. **A covered face is never labelled with a name** for anyone but oneself and staff.
5. **The witness pass and the gossip planner are bounded:** the first by deeds, the second by related pairs in talk range.
6. **No model runs on these paths.** Minds may *read* knowledge in their digests (RFC-0018 §3) and may tell or accuse through the same commands.

## Alternatives rejected

- **Keeping global names and only hiding them in the UI:** the name would still reach every client, and a modified client would show it.
- **Introductions by speech only:** fragile, and bound to languages that have patterns. The context menu is the reliable path, and speech is the flavourful one.
- **Gossip written by LLMs:** costly and slow for the common case. Rules spread deeds; templates speak them; a mind may add colour when it has a budget. RFC-0034's precedents can reuse its lines.
- **One awareness pair per villager:** a single public murder would add a pair to hundreds of mobiles. Collective shares make the same knowledge cost one pair per collective.
- **Knowledge outside the world, such as a side table in the broker:** it would not rewind or replay with the world, and guards and vendors could not read it.
- **Witnesses by radius without line of sight:** walls would leak crimes, and hiding would mean nothing.

## Rollout

1. **Phase 1 — names.** Descriptors and `Identity::label`. Per-viewer names in `0xAE`, `0x1C`, `0x11`, `0x88` and `0x98`. Introduction by speech pattern and by party. `Knows` gains data. Amend RFC-0016.
2. **Phase 2 — familiarity.** Recognized faces, the `Apresentar-se` context menu, and NPCs who learn and say the names of regulars (with RFC-0026's vendors).
3. **Phase 3 — deeds and witnesses.** Deed entities for RFC-0027's crimes, the witness pass with LOS, witnesses who call the guards. Amend RFC-0027.
4. **Phase 4 — gossip.** The planner, blurring, collective shares, forgetting, `news`, vendors who refuse.
5. **Phase 5 — players' tools.** Accusations, nicknames, a known-people gump (RFC-0010), masks and the `CoversFace` trait on items.

## Open questions

- **Descriptor language:** per shard, or per account (the client's language from `0xBF` subcommand `0x0B`)?
- **Whether a false name by menu is allowed**, or the menu always gives the true name and only speech can lie.
- **Known notoriety:** keep RFC-0027's global colours, or show red and gray only to those who know.
- **How long each deed kind is remembered**, and whether witnesses of a murder ever forget it.
- **Which regions are social places**, and the talk range.
- **Whether known names should decay** after a long time without meeting.
