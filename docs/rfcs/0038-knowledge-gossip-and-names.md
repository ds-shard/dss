# RFC-0038: Knowledge, Gossip, Witnessed Crime and Names You Learn

- **Status:** Proposed (2026-12-19)
- **Owner:** `uo-ecsr` (profiles, knowledge relations, deeds), `uo-world` (the identity label, per-viewer notoriety, the witness pass, the gossip planner, per-viewer names in packets), `uo-db` (storage and new `CommandKind`s)
- **Depends on:** [RFC-0006](0006-design-pillars.md) pillars B2 and B5, [RFC-0008](0008-op-log-ledger.md) (logged commands), [RFC-0016](0016-names-paperdolls-status.md) (names), [RFC-0018](0018-minds-off-the-tick.md) §6 (dense relations), [RFC-0027](0027-notoriety-and-guards.md) (crimes, guards)
- **Amends:** [RFC-0027](0027-notoriety-and-guards.md) §1, §3, §4, §6 and invariant 1 (notoriety and crimes become what each viewer knows)
- **Amends, when built:** RFC-0016 §2 and §3 (names become per viewer)
- **Design:** what this means in play lives in [the social world](../design/social-world.md) §6
- **Origin:** Owner's request and decisions (2026-12-19; 2026-12-24: a murder counts wherever its victim dies, and whoever did not see it does not know)

## Context

Today the shard knows everything for everyone:

1. **Names are global truth.** RFC-0016 sends a mobile's real name to anyone who clicks it, opens its paperdoll or reads its status bar.
2. **Notoriety is global truth.** RFC-0027 makes a criminal gray and a murderer red to the whole shard, whether or not anyone saw the crime.
3. **`Knows` is a bare tag.** `(Knows, target)` is already a `DontFragment` relation in `uo-ecsr`, with no data.

The owner's decisions:

- A stranger reads as **unknown** until they introduce themselves. What can be seen at once, such as race, stays easy to read.
- **Notoriety is not global.** You see someone as a criminal or a murderer only if you know what they did.
- **To lie, you change your apelido.** The apelido is the name you present to anyone you introduce yourself to.
- **Everyone has several profiles, even without wanting them.** Full plate armour makes you unknown, unless you always wear it.
- **Nothing known is forgotten**, but recognition goes through profiles: knowing someone does not mean you recognize them in another profile.

These wishes share one base: **what one entity knows about another, and how it learned it.** This RFC builds one knowledge system. Names, notoriety, witnessed crime and gossip all read it.

## Decision

### 1. Profiles: whom you can recognize

People recognize a *look*, not a database row. So knowledge points at **profiles**, not at characters.

- A **look** is computed from visible state. If the face is visible, the look is **the face**, and clothes do not change it. If the face is covered (an item with the `CoversFace` trait: full helms, masks, deep hoods), the look is the **covering outfit**: the covering items' kinds and their hue families, plus the cloak or robe hue family. Looks are coarse on purpose, so a scratch on a helm does not make a new person.
- A **profile** is an entity: `Profile { look, alias, worn_share }` with `(ProfileOf, character)`. Every character has its **face profile** from creation. A new covered look creates a new profile the first time the character wears it in anyone's view. This happens **involuntarily**: putting on full plate is enough. There are at most `MAX_PROFILES` per character (8 to start). Past that, the least worn covered profile is reused for the new look, and what others knew about it stays attached to it.
- **Race and sex stay visible in every profile**, because the body shows them.
- **A signature look.** `worn_share` is a moving average of how much of the character's online time is spent in each look. A covered profile whose share passes `SIGNATURE_SHARE` (60% to start) is a **signature** of its character: anyone who knows the face profile recognizes the signature look as the same person. "Unknown in full plate, unless you always wear it."

### 2. Knowledge is relations held by the knower, and it holds perceptions, not truth

Everything someone knows is a pair on the knower (pillar B2), stored `DontFragment` as RFC-0018 §6 decides for many-target relations:

| Pair | Data | Means |
| :--- | :--- | :--- |
| `(Knows, profile)` | `Acquaintance { familiarity, names, same_as, source, since_tick }` | I have met this profile; maybe I know names for it, maybe I know it is the same person as another profile |
| `(AwareOf, deed)` | `Awareness { source, hops, doer_seen, victim_seen, perceived_kind, clarity, since_tick }` | I know this deed happened, and what I believe about who did it to whom |

- `Knows` gains data and targets profiles. Before the change, the snapshot and fact code is checked against a data-carrying `DontFragment` pair, as RFC-0018 §6 requires.
- `names` holds **every apelido this profile ever presented to me**, newest last. Nothing is forgotten.
- `same_as` links profiles I know to be one person (§5). It also records how I learned it.
- `source` is one of `Introduced`, `Overheard { speaker }`, `Told { by }`, `Group` (party or guild), `Witnessed`, `Found`, `Signature`, `SawChange` and `Note`. The causal record answers "how do I know this?" (pillar B5).
- **A deed is an entity**: `Deed { kind, tick, place }` with `(DoneBy, doer)` and `(DoneTo, victim)`, pointing at characters. Deeds start with RFC-0027's acts: an assault, a murder, and looting a corpse. The deed's pairs hold the truth, for the op-log, chroniclers and staff. A knower's `Awareness` holds only what it perceived or was told.

### 3. Descriptors: what anyone can see

A **descriptor** is computed from the current look alone and never stored:

- **species or race and sex**, from the body (`um elfo`, `uma humana`, `um orc`);
- for a covered look, **the covering**: `um elfo de armadura de placas`, `uma humana mascarada`;
- for a face look, **one or two salient worn items** by layer order (cloak or robe, then armour, then hat), with their colour words: `um elfo de manto azul`.

It is short on purpose: it must fit a name label above a head. Its words come from the shard's string table, in the shard's language (Portuguese), like every other text the shard writes.

### 4. One label function decides every name a viewer receives

`Identity::label(world, viewer, target)` resolves the target's **current profile** and follows RFC-0027's per-viewer pattern:

1. **Oneself:** the true character name, with the current profile's apelido in brackets if it differs.
2. **Staff:** the true name, with the apelido in brackets.
3. **A known profile:** the newest name in `names` for that profile, or for a profile the viewer links to it through `same_as` or a signature.
4. **A public role:** a vendor, guard or banker reads as its role (`o ferreiro`) until its name is known. A creature reads as its species, which is already its name.
5. **Anyone else:** "unknown" plus the descriptor, `Elfo desconhecido` / `an unknown elf`. Past the familiarity threshold (§5) it reads `Elfo de manto azul (familiar)`.

The paperdoll (`0x88`) shows the same label. When the viewer knows several names for the person, a second line reads `também conhecido como …`.

**Every packet that carries a mobile's name** uses the label: the click label (`0x09` → `0xAE`), the speaker name in speech (`0x1C` / `0xAE` headers; overheard strangers appear in the journal as `Elfo desconhecido: …`), the status bar (`0x11`), the paperdoll (`0x88`), the all-names request (`0x98`), object property tooltips (`0xD6`) once they exist, and corpse names. When a label changes (a new introduction, a profile change in view), the shard re-sends the name-carrying packets the client caches. `wire-verifier` checks which packets ClassicUO caches names from before phase 1 lands. Speech becomes one packet build per listener for the name field. RFC-0022's `town` scenario measures that cost.

### 5. Learning who someone is

- **The apelido is the key.** Every profile has an `alias`. The face profile starts with the character's name. A new covered profile starts with none, and the first introduction under it asks the player to choose one through a text prompt. A player changes the apelido of the profile they are wearing with the context-menu entry `Mudar apelido` or the speech command `.apelido X`, as a logged `SetAlias`. **Lying means changing your apelido**; nothing else lets a player present a false name. Apelidos are not unique, so impersonating someone else's apelido is possible, and that is a feature.
- **Introducing yourself** always presents the current profile's apelido, as a logged `Introduce`. It can be done:
  - by speech: a said (not whispered) line matching an introduction pattern (`me chamo …`, `meu nome é …`, `my name is …`), heard by everyone in range. If the spoken name differs from the apelido, nobody learns anything, and the player is told privately to change the apelido first;
  - by the context-menu entry `Apresentar-se` on one target (`0xBF` subcommands `0x13` / `0x15`).
- **Groups.** Joining a party or guild introduces your current profile to every member.
- **Overhearing.** When an NPC who knows your apelido says it aloud ("Bem-vindo de volta, X"), every player who hears it learns it for that profile (`source: Overheard`). This is how names spread *over time* without anyone asking.
- **Familiarity.** On the gossip cadence (§7), each player or `Notable`-and-above mind accrues familiarity with the profiles in its view, using the visibility trackers the shard already keeps. Past `RECOGNIZE_FAMILIARITY` the profile is familiar (§4, step 5). Merchants past a second threshold with a regular ask for their name, learn the apelido, and greet them by it, which feeds overhearing.
- **Linking profiles.** A knower learns that two profiles are one person when:
  - it **sees the change**: the target's look changes while the knower has line of sight (putting on or taking off a helm in front of people reveals you), `source: SawChange`;
  - the covered profile is a **signature** of a face profile it knows (§1), `source: Signature`;
  - it is **told** so by gossip (§7), `source: Told`.
- **Private notes.** A player may tag any profile with a private note (`source: Note`). It shows instead of "unknown" for that player only, and never travels by gossip.

**Nothing known is forgotten.** Names, links and familiarity never decay. What stops recognition is a different profile, never time.

### 6. Witnessing a deed

When a deed happens, a **witness pass** runs once, at the tick of the deed. It picks every mobile within perception range (`WITNESS_RANGE`, 12 tiles to start) that is alive, not asleep and not the doer, and that has line of sight to the doer or the victim (`uo-data` 3D LOS). Each witness becomes aware with `source: Witnessed`. It also records:

- `doer_seen` and `victim_seen`: **the profiles the witness saw.** A doer who is `Hidden` leaves no `doer_seen`. A crime in full plate attaches to the plate profile, and the face profile stays clean for anyone who does not link the two;
- `perceived_kind`: **the deed as this witness judges it** (§8). An attack on someone who was innocent *to this witness* is an assault, and a killing of one is a murder.

Also:

- A surviving victim is a witness. A ghost knows its killer's profile.
- **A deed with no witness is still a deed.** It exists in the world and the op-log, but nobody knows it until someone sees its trace: the first mobile to see the victim's corpse becomes aware with `source: Found` and no doer.
- **Witnesses react through existing paths.** Townsfolk in a guarded area call the guards on a doer they recognize, which builds RFC-0027's follow-up. Witnesses flee or fight by their temper. A witness with a mind (RFC-0018) gets a wake reason `WitnessedDeed`.

### 7. Gossip spreads by rules, never by models

A **gossip planner** in `uo-world` runs on a cadence (`GOSSIP_TICKS`, 10 seconds of game time to start). It looks only at pairs of mobiles that are within talk range, idle, and related, meaning `(Knows, …)` either way or a shared collective. Inside social places (a region tag: tavern, market, well, temple) it looks at all pairs. For each pair:

- the teller picks its most **salient** item the listener lacks: a deed, or a profile link ("o cavaleiro de placas negras é o Corvo"). Salience = kind weight × freshness × closeness to the listener;
- the item passes with a chance that rises with salience and with the teller's opinion of the listener;
- a passed item is a logged `GameCommand::Tell { teller, listener, item }`, with `source: Told { by: teller }` and `hops + 1`.

**Details blur with each hop.** Hearsay cannot carry a face. A teller who knew the doer's apelido passes the **name** ("foi o Corvo!"). A teller who did not know it passes the **descriptor**, and that descriptor loses its item words first: `um elfo de manto azul` → `um elfo`. A listener recognizes a hearsay doer when its own label for someone matches the name, or when the current descriptor matches. `clarity` falls with hops, and listeners trust low-clarity rumours less.

**Collectives hold the common knowledge.** A collective (village, guild, garrison) holds `(AwareOf, deed)` with a `spread` share, so a public murder does not add a pair to every villager. A `Common` or `Inert` member counts as aware when a hash of (member, deed) falls under the share, which is deterministic and needs no storage. Tells inside a collective raise its share. Travelling merchants and shared members leak deeds between collectives. Town criers and chroniclers (RFC-0018 §7) raise a town's share at once for the most salient deeds.

**Gossip stops; knowledge stays.** Salience decays with time and hops, and below a floor a deed stops being *retold*. Nobody forgets it: awareness pairs stay. Their count is bounded because only witnesses, players and `Notable`-and-above minds hold individual pairs, and everyone else counts through collective shares. The op-log keeps every deed forever (pillar B3).

**Players gossip too.** Saying the keyword `novidades` / `news` to an NPC makes it tell its most salient item aloud, as a sentence from templates ("Dizem que um elfo mascarado matou o ferreiro perto do poço"). Players who hear it become aware. A player can **accuse** a profile through the context menu. The NPC becomes aware with `source: Told { by: player }`, weighted by its opinion of the player, so false accusations are possible and cost reputation when they fail.

### 8. Notoriety is what the viewer knows

This replaces the order of RFC-0027 §1. `Law::notoriety(world, viewer, target, tick)` resolves the target's current profile and the profiles the viewer links to it, then:

1. **Murderer (red):** an aggressive creature (its species is visible), or a profile the viewer holds at least `KNOWN_MURDERS` murders against (1 to start), witnessed or heard.
2. **Criminal (gray):** a profile the viewer knows a crime against that has not run out (`CRIMINAL_TICKS` from the deed).
3. **Attackable (gray):** a creature whose body is not human.
4. **Attackable (gray), to this viewer only:** the target attacked the viewer, or the viewer attacked the target, and that attack has not run out. This is unchanged from RFC-0027.
5. **Innocent (blue):** everyone else.

Also:

- **A crime is judged by each witness** through `perceived_kind`. An attack on someone who is blue *to that witness* is a crime in its eyes. Killing a murderer in front of people who did not know what the victim had done looks like murder to them.
- The doer reads `You've committed a criminal act!!` when the victim was blue **to the doer**.
- **Guards** can be called on a profile by a caller who knows a fresh crime by it, or knows it as a murderer. The guard-call window of RFC-0027 §5 becomes per caller.
- RFC-0027's `Murders` component stays as world truth, counting kills of victims who were blue to the killer. Staff and chroniclers read it; colours no longer do.
- **Consequences** read the same knowledge: vendors refuse to trade with a profile they know as a murderer (`Não vendo para assassinos`). The opinion of everyone aware of a deed drops toward the doer. The victim's collective and close relations get a wake reason, so their minds can plan revenge.
- When a viewer learns something that changes a colour, the shard redraws that mobile for that viewer alone with `0x77`.

### 9. Scale

At the target (100 players, 1,100 mobiles): about 100 players × about 200 known profiles is 20,000 `Knows` pairs. Profiles number at most 8 per character. Individual awareness belongs only to witnesses, players and `Notable`-and-above minds, and the rest is collective shares. Since nothing is forgotten, pairs grow with play. At a few hundred crimes a day with about 10 individual holders each, that is a few thousand pairs a day, well within what RFC-0018 §6 measured as cheap. The witness pass runs once per deed. The gossip planner's work is proportional to the related pairs within talk range, never to the world.

## Invariants

1. **Every name a client receives for another mobile is `Identity::label` for that viewer.** No packet carries a true name or an apelido to a viewer who has not learned it, except to staff.
2. **Every notoriety colour a client receives is computed from that viewer's knowledge.** No crime reaches a viewer's colours except by witnessing, being told, or a profile link.
3. **Knowledge changes only through logged commands** (`Introduce`, `SetAlias`, `Tell`, `Witness`, `LinkProfiles`, `SetNote`). Planners decide; commands carry the result, as in RFC-0027. Replay re-runs the commands, never the dice.
4. **Knowledge holds perceptions.** A knower never holds a true doer, name or profile link unless it perceived it or was told it.
5. **Nothing known is removed by time.** No command forgets knowledge; recognition fails only through profiles.
6. **The witness pass and the gossip planner are bounded:** the first by deeds, the second by related pairs in talk range.
7. **No model runs on these paths.** Minds may *read* knowledge in their digests (RFC-0018 §3) and may tell or accuse through the same commands.

## Alternatives rejected

- **Keeping global names and hiding them in the UI:** the name would still reach every client, and a modified client would show it.
- **Global notoriety (RFC-0027 as written):** a crime nobody saw would be known everywhere, and masks and witnesses would mean nothing. Rejected by the owner.
- **Free lying by speech ("me chamo" anything):** a slip of the keyboard would become a new identity, and lying would cost no thought. The apelido makes lying a deliberate act.
- **One identity per character:** full plate and masks could not hide anyone, and secret identities would be impossible.
- **Forgetting names and deeds over time:** rejected by the owner. Profiles give anonymity without amnesia.
- **Gossip written by LLMs:** costly and slow for the common case. Rules spread deeds, and templates speak them. A mind may add colour when it has a budget, and RFC-0037's precedents can reuse its lines.
- **One awareness pair per villager:** a single public murder would add a pair to hundreds of mobiles. Collective shares make it one pair per collective.
- **Knowledge outside the world:** it would not rewind or replay, and guards and vendors could not read it.
- **Witnesses by radius without line of sight:** walls would leak crimes, and hiding would mean nothing.

## Rollout

1. **Phase 1 — names.** Face profiles, apelidos, descriptors and `Identity::label`. Per-viewer names in `0xAE`, `0x1C`, `0x11`, `0x88` and `0x98`. Introduction by speech and by party. `Knows` gains data and targets profiles. Amend RFC-0016.
2. **Phase 2 — profiles.** `CoversFace`, covered looks, involuntary profiles, signature shares, linking by seeing the change, `Apresentar-se` and `Mudar apelido`, familiarity, and NPCs who greet regulars by apelido (with RFC-0026's vendors).
3. **Phase 3 — deeds, witnesses and notoriety.** Deed entities for RFC-0027's acts, the witness pass with LOS, per-viewer notoriety and guard calls, and witnesses who call the guards. Amend RFC-0027.
4. **Phase 4 — gossip.** The planner, blurring, collective shares, `news`, and vendors who refuse.
5. **Phase 5 — players' tools.** Accusations, private notes, and a known-people gump (RFC-0010) listing profiles, names and links.

### Built so far

A first slice of phase 3 stands on characters, before there are profiles (phase 2) and deed entities:

- **The witness pass** (`ShardState::witnesses`) follows §6, but it needs line of sight to the doer: a doer nobody sees leaves nobody aware. Witnesses are people, players or not, who are awake, and the victim, at any distance and even knocked out. The bite of a poison tells nobody who gave it; the act of poisoning does.
- **A fresh crime** is known to its doer and its witnesses for `CRIMINAL_TICKS`. Who knows is planner state, as RFC-0027's criminal flag was, and a restart forgives it.
- **A murder** is remembered for good: `(KnownMurders(n), murderer)`, `DontFragment`, set by the logged `SetSocialRelation`. When the victim dies, it and the people within `WITNESS_RANGE` who see it fall add one to `n` if they knew of the murderer's crime, or if they saw the murderer strike the last blow outside the Labyrinth. A crime done in Rafdonia whose victim dies on a labyrinth floor is counted by the same rule.
- **Colors, guard calls and looting** read what the viewer knows (§8), with `KNOWN_MURDERS` at 1. Evidence accepted by an authority tells whoever presented it.
- **World truth** decides nothing about crimes. Only Britannia's moongates asked for it, and they are gone (RFC-0024 §6); `Murders` keeps the count, and only its own mobile knows it.

Not built: `perceived_kind` (a crime is judged by what its doer knows), finding a corpse, witnesses who call the guards, and vendors who refuse. A murderer saved before this slice is blue to everyone until seen again.

## Open questions

- **`KNOWN_MURDERS`:** red after one known murder, or more?
- **How coarse looks are:** which items count as covering, and how many hue families there are.
- **`SIGNATURE_SHARE`** and the window of the moving average.
- **Which regions are social places**, and the talk range.
