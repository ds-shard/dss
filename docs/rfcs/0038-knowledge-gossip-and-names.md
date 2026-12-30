# RFC-0038: Knowledge, Gossip, Witnessed Crime and Names You Learn

- **Status:** Accepted (2026-12-30; proposed 2026-12-19)
- **Owner:** `uo-ecsr` (profiles, knowledge relations, deeds), `uo-world` (the identity label, per-viewer notoriety, the witness pass, the gossip planner, per-viewer names in packets), `uo-db` (storage and new `CommandKind`s)
- **Depends on:** [RFC-0006](0006-design-pillars.md) pillars B2 and B5, [RFC-0008](0008-op-log-ledger.md) (logged commands), [RFC-0016](0016-names-paperdolls-status.md) (names), [RFC-0018](0018-minds-off-the-tick.md) §6 (dense relations), [RFC-0027](0027-notoriety-and-guards.md) (crimes, guards)
- **Amends:** [RFC-0027](0027-notoriety-and-guards.md) §1, §3, §4, §6 and invariant 1 (notoriety and crimes become what each viewer knows), [RFC-0016](0016-names-paperdolls-status.md) §2 and §3 (names become per viewer; not built yet)
- **Amended by:** [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §3 (§6 and §7: recording orbs and truth magic count as evidence of a witnessed crime), [RFC-0066](0066-field-of-view.md) §2 (§6: a player who looks the other way is no witness)
- **Design:** what this means in play lives in [the social world](../design/social-world.md) §6
- **Origin:** Owner's request and decisions (2026-12-19; 2026-12-24: a murder counts wherever its victim dies, and whoever did not see it does not know; 2026-12-25: a murderer is red only to a direct witness, and rumours and gossip form a system of information in which "truth is more about structure than what really happened")

## Context

Today the shard knows everything for everyone:

1. **Names are global truth.** RFC-0016 sends a mobile's real name to anyone who clicks it, opens its paperdoll or reads its status bar.
2. **Notoriety is global truth.** RFC-0027 makes a criminal gray and a murderer red to the whole shard, whether or not anyone saw the crime.
3. **`Knows` is a bare tag.** `(Knows, target)` is already a `DontFragment` relation in `uo-ecsr`, with no data.

The owner's decisions:

- A stranger reads as **unknown** until they introduce themselves. What can be seen at once, such as race, stays easy to read.
- **Notoriety is not global.** You see a murderer as red only if you were a direct witness.
- **Truth is structure.** What people hold for true comes from who told whom, through how many mouths and with whose word behind it, never from what really happened. A false rumour can stand as truth, and a real murder can stay unknown.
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
| `(AwareOf, deed)` | `Awareness { source, doer_seen, victim_seen, perceived_kind, since_tick }` | I saw this deed, or found its trace, and what I saw of who did it to whom |
| `(Holds, tale)` | `Holding { words, hops, since_tick }` | I was told this (§7), and by which first tellers it reached me |

- `Knows` gains data and targets profiles. Before the change, the snapshot and fact code is checked against a data-carrying `DontFragment` pair, as RFC-0018 §6 requires.
- `names` holds **every apelido this profile ever presented to me**, newest last. Nothing is forgotten.
- `same_as` links profiles I know to be one person (§5). It also records how I learned it.
- `source` is one of `Introduced`, `Overheard { speaker }`, `Told { by }`, `Group` (party or guild), `Signature`, `SawChange` and `Note` for a profile, and `Witnessed` or `Found` for a deed: nobody becomes aware of a deed by hearing of it. The causal record answers "how do I know this?" (pillar B5).
- **A deed is an entity**: `Deed { kind, tick, place }` with `(DoneBy, doer)` and `(DoneTo, victim)`, pointing at characters. Deeds start with RFC-0027's acts: an assault, a murder, and looting a corpse. The deed's pairs hold the truth, for the op-log, chroniclers and staff. A knower's `Awareness` holds only what it perceived.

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

**Every packet that carries a mobile's name** uses the label: the click label (`0x09` → `0xAE`), the tooltip (`0xD6`, RFC-0010 §3), the speaker name in speech (`0x1C` / `0xAE` headers; overheard strangers appear in the journal as `Elfo desconhecido: …`), the status bar (`0x11`), the paperdoll (`0x88`), the all-names request (`0x98`), object property tooltips (`0xD6`) once they exist, and corpse names. When a label changes (a new introduction, a profile change in view), the shard re-sends the name-carrying packets the client caches. `wire-verifier` checks which packets ClassicUO caches names from before phase 1 lands. Speech becomes one packet build per listener for the name field. RFC-0022's `town` scenario measures that cost.

### 5. Learning who someone is

- **The apelido is the key.** Every profile has an `alias`. The face profile starts with the character's name. A new covered profile starts with none, and the first introduction under it asks the player to choose one through a text prompt. A player changes the apelido of the profile they are wearing with the context-menu entry `Mudar apelido` or the speech command `.apelido X`, as a logged `SetAlias`. **Lying means changing your apelido**; nothing else lets a player present a false name. Apelidos are not unique, so impersonating someone else's apelido is possible, and that is a feature.
- **Introducing yourself** always presents the current profile's apelido, as a logged `Introduce`. It can be done:
  - by speech: a said (not whispered) line matching an introduction pattern (`me chamo …`, `meu nome é …`, `my name is …`), heard by everyone in range. If the spoken name differs from the apelido, nobody learns anything, and the player is told privately to change the apelido first;
  - by the context-menu entry `Apresentar-se` on one target (`0xBF` subcommands `0x13` / `0x15`; the menus are built, RFC-0010 §3, this entry is not).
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

> Amended by [RFC-0066](0066-field-of-view.md) §2: a player who looks the other way is no witness. The victim still knows who struck it.

> Amended by [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §3, accepted 2026-12-30, not built yet: recording orbs and truth magic count as evidence of a witnessed crime.

When a deed happens, a **witness pass** runs once, at the tick of the deed. It picks every mobile within perception range (`WITNESS_RANGE`, 12 tiles to start) that is alive, not asleep and not the doer, and that has line of sight to the doer or the victim (`uo-data` 3D LOS). Each witness becomes aware with `source: Witnessed`. It also records:

- `doer_seen` and `victim_seen`: **the profiles the witness saw.** A doer who is `Hidden` leaves no `doer_seen`. A crime in full plate attaches to the plate profile, and the face profile stays clean for anyone who does not link the two;
- `perceived_kind`: **the deed as this witness judges it** (§8). An attack on someone who was innocent *to this witness* is an assault, and a killing of one is a murder.

Also:

- A surviving victim is a witness. A ghost knows its killer's profile.
- **A deed with no witness is still a deed.** It exists in the world and the op-log, but nobody knows it until someone sees its trace: the first mobile to see the victim's corpse becomes aware with `source: Found` and no doer.
- **Witnesses react through existing paths.** Townsfolk in a guarded area call the guards on a doer they recognize, which builds RFC-0027's follow-up. Witnesses flee or fight by their temper. A witness with a mind (RFC-0018) gets a wake reason `WitnessedDeed`.

### 7. Tales: what people say, and what becomes true

> Amended by [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §3, accepted 2026-12-30, not built yet: recording orbs and truth magic count as evidence of a witnessed crime.

The owner set the principle: truth is structure. The mechanism below is this RFC's proposal, and every number in it is provisional.

**What is said is not what happened.** A deed is an event, and only eyes reach it (§6). What travels by mouth is a **tale**, an entity of its own: `Tale { kind, place, since_tick }`, with `(About, whom)` and `(Against, victim)`. "The Crow murdered the smith by the well" is a tale. A witness starts one by telling what it saw, and so does anyone who lies or got it wrong. A tale names **no deed**, and nothing in the game can look up whether there was one. Whoever says the same thing (same kind, same person, same victim) adds to the same tale.

**Conviction comes from the shape of the telling.** A holding keeps its **roots**: the first tellers whose word reached this knower, eight at most. A story heard from ten people who all had it from one is one root. Each root weighs once, by its tie to the knower:

| The root is | Weighs |
| :--- | :--- |
| a stranger | 1 |
| someone the knower knows, or of a collective they share | 2 |
| an institution of the knower's community that vouches for it: a guard, a guild officer, a priest, a town crier, or whoever sealed a document that says it | 3 |

An institution **vouches** only for what it saw, sealed or holds for true, and then becomes a root of its own: a priest who heard one stranger still says "they say". A denial is a word too, and weighs against. The sum decides what the knower makes of it:

- **1 or 2, a rumour:** retold as "they say", and nobody acts on it;
- **3 or more, a conviction:** the knower holds it for true, says it without "they say", and acts on it;
- **0 or less, a disbelief:** the knower stops retelling it. Below 0 the tale is dead to it, and it thinks less of the roots that stand by it.

So three strangers who agree on a lie make a truth, a sealed paper makes one at once, and a real murder told by one stranger stays a rumour. One well-placed denial can undo either.

**Truth is local.** A collective (village, guild, garrison) holds tales as its members do, with a `spread` share, so one telling does not add a pair to every villager. What most of a collective holds with conviction is **the truth there**, and its people act on it. The next village may hold the denial, and both are right at home. No view from above settles it: the op-log ties a tale to its first `Tell` for the shard's staff alone.

**Who tells whom.** A **gossip planner** in `uo-world` runs on a cadence (`GOSSIP_TICKS`, 10 seconds of game time to start). It looks only at pairs of mobiles that are within talk range, idle, and related, meaning `(Knows, …)` either way or a shared collective. Inside social places (a region tag: tavern, market, well, temple) it looks at all pairs. For each pair:

- the teller picks its most **salient** item the listener lacks: a tale, or a profile link ("o cavaleiro de placas negras é o Corvo"). Salience = kind weight × freshness × closeness to the listener. A witness's own deed counts as a tale it has not told yet;
- the item passes with a chance that rises with salience and with the teller's opinion of the listener;
- a passed item is a logged `GameCommand::Tell { teller, listener, item }`. It carries the teller's roots, or the teller as the root when it saw the deed or made it up.

**Details blur with each hop.** Hearsay cannot carry a face. A teller who knew the doer's apelido passes the **name** ("foi o Corvo!"). A teller who did not know it passes the **descriptor**, and that descriptor loses its item words first: `um elfo de manto azul` → `um elfo`. A listener takes someone for the person of a tale when its own label for them matches the name, or when their current descriptor matches. So the wrong elf in a blue cloak can pay for it.

**Tales cross between collectives** with travelling merchants and shared members. Town criers and chroniclers (RFC-0018 §7) raise a town's share at once for the most salient ones they hold for true.

**Gossip stops; knowledge stays.** Salience decays with time and hops, and below a floor a tale stops being *retold*. Nobody forgets it. The pairs are bounded because only players and `Notable`-and-above minds hold individual ones: a `Common` or `Inert` member counts as a holder when a hash of (member, tale) falls under its collective's share, which is deterministic and needs no storage. The op-log keeps every telling forever (pillar B3).

**Players are part of it.** Saying the keyword `novidades` / `news` to an NPC makes it tell its most salient item aloud, as a sentence from templates ("Dizem que um elfo mascarado matou o ferreiro perto do poço"). Players who hear it hold the tale. A player can **accuse** or **deny** through the context menu, about any profile and with or without having seen anything: the NPC then holds the tale with that player as a root. Lying is possible and pays or costs by the same rule: whoever comes to disbelieve a tale thinks less of its roots.

### 8. Colour is what you saw; what you heard is words

This replaces the order of RFC-0027 §1. `Law::notoriety(world, viewer, target, tick)` resolves the target's current profile and the profiles the viewer links to it **by its own eyes** (`SawChange` or `Signature`), then:

1. **Murderer (red):** an aggressive creature (its species is visible), or a profile the viewer **saw** commit a murder. One is enough. The victim is a witness.
2. **Criminal (gray):** a profile the viewer saw commit a crime that has not run out (`CRIMINAL_TICKS` from the deed).
3. **Attackable (gray):** a creature whose body is not human.
4. **Attackable (gray), to this viewer only:** the target attacked the viewer, or the viewer attacked the target, and that attack has not run out. This is unchanged from RFC-0027.
5. **Innocent (blue):** everyone else, however bad their name is.

**No tale ever changes a colour.** The owner decided it for red (2026-12-25); gray follows it provisionally. Somebody a whole town calls a murderer is still blue to a player who saw nothing, who must weigh the word of the town.

Also:

- **A crime is judged by each witness** through `perceived_kind`. An attack on someone who is blue *to that witness* is a crime in its eyes. Killing a murderer in front of people who did not know what the victim had done looks like murder to them.
- The doer reads `You've committed a criminal act!!` when the victim was blue **to the doer**.
- **Guards** can be called on a profile by a caller who saw a fresh crime by it, or saw it murder. The guard-call window of RFC-0027 §5 becomes per caller.
- **A charge.** Evidence an authority accepts convinces the law, not whoever carried it. The accused is **charged**: anyone in a guarded area can call the guards on them, a crime for `CRIMINAL_TICKS` and a murder until a guard is sent for it. It changes no colour and no murder count, since a paper proves what its seal says and not what happened. The charge is a tale the law's own collective holds, once there are tales.
- RFC-0027's `Murders` component stays as world truth, counting kills of victims who were blue to the killer. Staff and chroniclers read it; colours no longer do, except one's own.
- **Consequences** read convictions as well as sight: vendors refuse to trade with a profile they hold for a murderer (`Não vendo para assassinos`), guards keep an eye on it, and opinions of it drop. The victim's collective and close relations get a wake reason, so their minds can plan revenge, on the right person or not.
- When a viewer sees something that changes a colour, the shard redraws that mobile for that viewer alone with `0x77`.

### 9. Scale

At the target (100 players, 1,100 mobiles): about 100 players × about 200 known profiles is 20,000 `Knows` pairs. Profiles number at most 8 per character. Individual awareness and holdings belong only to witnesses, players and `Notable`-and-above minds, and the rest is collective shares. Since nothing is forgotten, pairs grow with play. At a few hundred crimes a day with about 10 individual holders each, that is a few thousand pairs a day, well within what RFC-0018 §6 measured as cheap. The witness pass runs once per deed. The gossip planner's work is proportional to the related pairs within talk range, never to the world.

## Invariants

1. **Every name a client receives for another mobile is `Identity::label` for that viewer.** No packet carries a true name or an apelido to a viewer who has not learned it, except to staff.
2. **Every notoriety colour a client receives is computed from what that viewer saw.** No crime reaches a viewer's colours by being told, by a document or by a profile link it did not see for itself.
3. **Knowledge changes only through logged commands** (`Introduce`, `SetAlias`, `Tell`, `Witness`, `LinkProfiles`, `SetNote`). Planners decide; commands carry the result, as in RFC-0027. Replay re-runs the commands, never the dice.
4. **Knowledge holds perceptions.** A knower never holds a true doer, name or profile link unless it perceived it or was told it.
5. **Nothing known is removed by time.** No command forgets knowledge; recognition fails only through profiles.
6. **The witness pass and the gossip planner are bounded:** the first by deeds, the second by related pairs in talk range.
7. **Nothing checks a tale against what happened.** No rule of the game reads a `Deed`'s pairs, `Murders` or the op-log to weigh what somebody said; conviction is a function of roots, ties and denials alone.
8. **No model runs on these paths.** Minds may *read* knowledge in their digests (RFC-0018 §3) and may tell or accuse through the same commands.

## Alternatives rejected

- **Keeping global names and hiding them in the UI:** the name would still reach every client, and a modified client would show it.
- **Global notoriety (RFC-0027 as written):** a crime nobody saw would be known everywhere, and masks and witnesses would mean nothing. Rejected by the owner.
- **Free lying by speech ("me chamo" anything):** a slip of the keyboard would become a new identity, and lying would cost no thought. The apelido makes lying a deliberate act.
- **Red by hearsay:** a rumour would paint a person for everyone it reached, and colour would stop meaning "I saw it". Rejected by the owner.
- **A truth value on tales** (or a lie detector, or an oracle spell that asks the op-log): it would settle every dispute from above, against the owner's decision that truth is structure, and convincing people would win nothing.
- **Counting tellers instead of roots:** one loud liar with ten friends would weigh as ten witnesses, and nobody could ever trace a story to its start.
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
4. **Phase 4 — tales.** Tale entities and holdings, roots and conviction, the planner, collective shares and local truth, blurring, and `news`.
5. **Phase 5 — what follows.** Accusing and denying, vendors who refuse, guards who watch, charges as tales, private notes, and a window (RFC-0010) of the people, names and tales one knows.

### Built so far

A first slice of phase 3 stands on characters, before there are profiles (phase 2) and deed entities:

- **The witness pass** (`ShardState::witnesses`) follows §6, but it needs line of sight to the doer, and light enough to make out who it is (RFC-0041 §2): a doer nobody sees leaves nobody aware. Witnesses are players and the townsfolk (whoever keeps a post of the config) who are awake, and the victim, at any distance and even knocked out. The bite of a poison tells nobody who gave it; the act of poisoning does.
- **A fresh crime** is known to its doer and its witnesses for `CRIMINAL_TICKS`. Who knows is planner state, as RFC-0027's criminal flag was, and a restart forgives it.
- **A murder** is remembered for good: `(KnownMurders(n), murderer)`, `DontFragment`, set by the logged `SetSocialRelation`. When the victim dies, it and the witnesses within `WITNESS_RANGE` who see it fall add one to `n` if they saw the murderer's crime against it, or saw the murderer strike the last blow outside the Labyrinth. Having seen another crime by the same person is not enough. A crime done in Rafdonia whose victim dies on a labyrinth floor is counted by the same rule.
- **Colors, guard calls and looting** read what the viewer saw (§8). One murder seen is enough.
- **A charge** (§8) is planner state in `Law`, so a restart drops it, though the seal it came from stays broken. No play path issues a crime document yet (#261).
- **World truth** decides nothing about crimes. Only Britannia's moongates asked for it, and they are gone (RFC-0024 §6); `Murders` keeps the count, and only its own mobile knows it.

Not built: `perceived_kind` (a crime is judged by what its doer knows), finding a corpse, and witnesses who call the guards. A murderer saved before this slice is blue to everyone until seen again.

A first slice of phase 4 is the ground the planner stands on, in `uo-ecsr` (#422):

- **`Tell`** (code 360) is logged: a teller **swears** it saw it, **vouches** for what it heard or read, **repeats** what it was told, or **denies** it, to hearers who take over the words it goes by. With no hearers it is a witness who has told nobody yet.
- **A word is its giver's, and the last one counts.** Every word carries the tick it was given at. Whoever hears an older word of the same voice keeps the newer, whoever brings either, so taking something back works as far as the news of it travels.
- **Eight voices**, those that weigh most to the listener, whoever came first. What finds no room is forgotten. By these two rules a listener holds the same in whatever order it hears the same words, and people who go on telling each other a tale come to rest.
- **Weights and conviction** are §7's table. An institution of the knower's community is a founder or an officer of a collective they share.
- **`Tale`** has no `place` yet, and its kinds are `assault` and `murder`. It is about characters, as long as there are no profiles.
- **Local truth** (`is_true_in`) counts the mobiles of a collective that are convinced: more than half. There are no collective shares yet.

The planner itself is in `uo-world` (`gossip.rs`, #422):

- **The townsfolk who saw** an assault or a murder swear to it by themselves. A player who saw it does not: a player's word is theirs to give, and lying or keeping quiet is a choice too.
- **Every `GOSSIP_TICKS`** (10 s), one voice in earshot tells aloud the most salient tale that is news to somebody who hears it: players and townsfolk within speech range, whoever they are. Nobody is told twice what they know, and the townsfolk take turns at speaking first. So that a flood of tales cannot stall the shard, a teller goes through its fifty most salient tales only (`news` reaches the rest), and an officer makes up its mind on eight a round.
- **Salience is the time a tale has left:** two hours for a murder and twenty minutes for an assault, halved by each mouth it went through, since this teller last learned something of it. Whoever tells of a murder leaves out the blow that began it, not one struck since.
- **How it is said shows how sure the teller is:** "I saw Ann murder Bob!", "Ann murdered Bob.", "They say Ann murdered Bob."
- **`news` or `novidades`**, said within four tiles, gets the nearest one's best tale, one the asker lacks first and however old. With none: "I have heard nothing of note."
- **A town** is a collective: the guarded area a post is in, or Rafdonia for the rest. The priest, the guild officer and the Crown's collector are its officers, so once they are convinced they vouch, and the town follows. Players belong to no town yet: a townsperson's word weighs one to them, and they judge for themselves.

- **`onde`, `cadê` or `where`** with a name or a trade, said as near, gets where that one is and which way ("Brom está na estalagem, ao norte daqui."): the townsfolk of the plaza leave their posts by the hour (RFC-0018 §1).

Not built of phase 4: opinions and chance in who tells whom, `(Knows, …)` pairs, criers, blurring, and tales that travel with people between towns by themselves.

A first slice of phase 5 lets players speak for themselves (`testimony.rs`, #423):

- **A sentence said aloud is that player's word,** true or not: "I saw Ann murder Bob", "Ann attacked me", "Ann murdered Bob", "Ann did not murder Bob", "Ann never attacked Bob". They are the townsfolk's own sentences, so one learns them by ear. Everyone in earshot holds the tale from then on. This stands in for the context menu of §7, and it works for people who are not there.
- **A player has breath for ten lines, and for two more each second** (`speech.rs`, #427; provisional). A line said without breath is heard by nobody, though a cry for the guards still brings them, and the player is told once. Each line is weighed against every tale those near hold, so one player who never stopped would slow the shard.
- **"They say Ann murdered Bob"** passes on what the player heard and adds no voice to it. From somebody who heard nothing it is that player's own word.
- **The nearest of the townsfolk within four tiles answers** by how sure it is now: "So thou sayest.", "Then it is true!", "I do not believe thee.", "Then it was a lie!", or "I saw it too!".
- **Vendors refuse** whoever they hold for a murderer, deserved or not: "I do not trade with murderers." Each goes by its own conviction, so it trades again as soon as enough people deny the tale to it.
- **Whoever speaks for a town changes its mind** when the word of the people no longer holds the tale up: it denies what it vouched for, and tells the town so ("Ann did not murder Bob."). Officers do not count each other's word for this, or two of them would hold a dead tale up between them. What one saw it stands by.
- **Backing dead tales costs one's word.** A tale is dead to a listener while more weight stands against it than for it. The word of whoever backs two such tales (`TALES_TO_DOUBT`) weighs nothing to that listener. Nothing keeps a score: whom a listener doubts is worked out each time from the tales it holds, so taking a word back, or the town coming round, mends it at once, and whoever keeps changing sides takes no more from anyone than once. The denials of those who back dead tales bury none, so a tale the listener holds for true never counts against its backers, and two camps that bury each other's tales are both still heard. A true tale that enough people deny costs just the same.
- **Nobody is talked out of what it saw:** whoever swore to a tale holds it for true whatever the others say.
- **`[tales` lists what the player was told** (`hearsay.rs`): each tale with who says so and who denies it, in a window where the client draws them and in messages elsewhere. It says neither how sure to be nor whether it happened. People and names join it with profiles (phase 2).

Not built of phase 5: guards who watch, charges as tales, forgeries that pass (#423), and private notes.

## Open questions

> Accepted on 2026-12-30 with these still open. Whoever builds one of them asks the owner first, and the answer goes here.

- **May proof read what happened?** Invariant 7 lets no rule read the op-log to weigh what somebody said, and a lie detector is among the rejected alternatives. [RFC-0064](0064-raphdonia-districts-economy-and-polities.md) §3, accepted on the same day, has recording orbs that keep op-log events as evidence, and truth magic that settles hearings. It amends §6 and §7, but says nothing of the invariant. The owner decides which holds (raised as both were accepted, 2026-12-30).
- **May memory be erased?** By invariant 5 no command forgets what somebody knows. The Blessing of Lethe of [RFC-0062](0062-six-material-tiers-numbers-items-and-resonance.md) §6 erases what the townsfolk remember; that RFC leaves open how the two meet.
- **The numbers of §7:** what each root weighs, where conviction starts, and how much of a collective makes its truth. All provisional.
- **A good forgery:** an authority sees through every forged seal today. By §7 it should take a convincing one for true, and the skill of whoever looks should decide.
- **How coarse looks are:** which items count as covering, and how many hue families there are.
- **`SIGNATURE_SHARE`** and the window of the moving average.
- **Which regions are social places**, and the talk range.
