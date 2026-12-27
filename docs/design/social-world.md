# The Social World: Protagonism, Crises and Collectives

- **Status:** Living design document. Points marked *(proposed)* are suggestions not yet settled by the owner.
- **Settled by:** the project owner
- **Built by:** [RFC-0018](../rfcs/0018-minds-off-the-tick.md) (minds, budgets, wake-ups, relation storage), on the pillars of [RFC-0006](../rfcs/0006-design-pillars.md) (B2 flat-ontology polities, B5 tiered agency and legible apophenia)

The shard aims at about 100 players and 1,100 mobiles living among each other, of which a few hundred think with decision models. What makes it unusual is not the head count but the density of their ties: everyone builds relations, and relations build on relations (economies, groups, collectives). This document fixes how that society is shaped.

## 1. Everything social is an entity

A person, an animal, a guild, a family, a market, a village, a cult, an army, a crisis, a god, a miasma and a chronicle are all entities. Nothing social is a global flag or a hard-coded table (pillar B2).

- **Relations are pairs.** Who knows whom, who likes whom and how much, who owes whom, who trades with whom, who serves whom: each is a relation from one entity to another, with a weight or an amount where it has one.
- **Relations of relations are entities.** A guild is not "a list of members": it is an entity, and membership is a relation to it, carrying a role (founder, officer, recruit). The guild can then hold its own relations: it owes a bank, it is at war with a clan, it serves a god, it belongs to a polity. There is no limit to how deep this goes, and no special case for it.
- **Claims are physical where they can be.** A debt, a deed, a charter or a contract is backed by an item that can be stolen, forged, burnt or rewound (B2). The relation says what the world believes; the item is the evidence.
- **Collectives have a character** *(proposed)*. Each collective keeps aggregates that change slowly: cohesion, wealth, reputation, threat, morale. Minds read these to reason about a collective without walking every member.

## 2. Tiers of protagonism

Not everyone in the world thinks equally often or equally deeply. Each mind sits on a tier; the tier says how much attention the world pays to it. Budgets and models per tier are engineering and live in RFC-0018 §1. What each tier *means*:

| Tier | Who | How they live |
| :--- | :--- | :--- |
| `Inert` | a common animal, scenery folk | Routines and rules only. They never think, but they can be promoted when something extraordinary touches them. |
| `Common` | most townsfolk | Daily routines. Only an extraordinary event makes them stop and decide, and even then it is one decision. |
| `Notable` | named characters with a role in a collective: a merchant, a captain, a priest | React to what concerns them and to their collective. |
| `Prominent` | the 3 or 4 heroes of the shard, and every crisis while it is active | Think often and plan ahead. They are the cast the stories follow. |
| `Slow` | gods, polities, the grand plan of a crisis | Rich access, but they replan rarely (about once a month) from the state of the world as a whole, and act through their agents. |
| `Chronicler` | the shard's chroniclers and heralds | Watch history and tell it. What they write enters the world as books, rumours and proclamations. |

### Promotion and demotion

Tiers are not fixed. A rabbit that survives a dragon's fire, a farmer who rallies a village against goblins, a recruit who kills a hero: each can rise. A hero who retires or is broken can fall.

- **Triggers** *(proposed)*: surviving or causing something extraordinary, taking the lead of a collective, being chosen by a god, killing or saving a protagonist.
- **Homeostasis:** the `Prominent` cast stays around its target size (3 or 4 heroes). When a hero falls, the world looks for a candidate to rise; when there are too many, the least active one steps back (pillar B5).
- **Always legible:** every promotion or demotion is a logged command with a sign the players can see: a title, a rumour, a chronicle entry, a change in how others treat the character.

## 3. Crises

A crisis is an entity with a life of its own: a goblinoid invasion, a polluting miasma, a plague, a famine, a succession war. It has:

- **a territory**, the area it claims or affects (for spreading phenomena such as a miasma, marks on the terrain, RFC-0009);
- **agents**, the entities it acts through (the goblin warbands, the cultists who feed the miasma), linked to it like members to a collective;
- **a stage** in its life *(proposed)*: seed, escalation, peak, resolution, aftermath;
- **a grand plan**, held at the `Slow` tier and revised rarely, from aggregates such as its strength, its losses and the resistance it meets;
- **tactical thinking** at the `Prominent` tier while it is escalating or at its peak.

A stage change is an event the whole region feels: it wakes the minds it concerns, it can promote locals who resist, and it leaves a trace in the chronicles. Players can end a crisis. Its aftermath stays in the world as ruins, scars on the land, changed reputations and new collectives born from the struggle.

## 4. Collectives

Guilds, families, villages, markets, cults, armies, invasions and polities are all collectives, and they nest: a family belongs to a village, a village to a polity, a warband to an invasion.

- **Membership has roles**, and roles carry duties and rights.
- **Decisions** come from the collective's leader, if it has a mind, or from rules over its aggregates.
- **Players and mobiles belong to the same collectives** *(proposed)*, under the same rules: a player can serve a merchant prince who is a mobile, and a mobile can join a player's guild.
- **Collectives rise and fall:** they form around shared interests or crises, split, merge and dissolve, and each of these is history the chroniclers can tell.

## 5. Legibility

Whatever thinks in the world must be readable by the people who play in it (pillar B5). Every plan, betrayal, promotion, alliance and stage change produces a sign inside the game and a causal entry in the op-log. Black-box decisions never override what players can understand.

## 6. Knowledge, rumours and names

Nobody in the world knows everything. Each person knows what they saw, what they were told and whom they have met, and what they know may be wrong. Settled by the owner on 2026-12-19 and 2026-12-25; built by [RFC-0038](../rfcs/0038-knowledge-gossip-and-names.md).

- **Strangers are strangers.** A player you have never met reads as "an unknown elf". You see their race at once; you learn their name when they introduce themselves, when you hear someone call them by it, or through a shared party or guild.
- **The apelido is how you present yourself.** Introducing yourself always gives your current apelido. To lie, you change it; there is no other way to give a false name.
- **Everyone has several profiles.** People recognize a face, not a record. Covering your face (full plate, a mask) makes you someone else, unknown even to friends, unless that is how you always look. Each profile has its own apelido. Putting on your helm in front of people reveals that the knight and you are the same.
- **Nothing is forgotten.** Names and links stay known for good. What protects anonymity is a different profile, never time.
- **Colour is what you saw.** You see a murderer as red only if you were there. Crimes are as public as their witnesses: a murder in a crowded market is known at once; one in a dark alley is known by nobody until the body is found. Each witness judges by what it knew of the victim. What you only heard comes as words, and you decide what to make of them.
- **Truth is structure, not fact.** A story becomes true in a place because of who tells it: how many people it started from, how close they are, and whose seal is on it. Nothing in the world can check it against what happened. *Example:* the Crow murders the smith in an alley, and only a beggar sees it. The beggar tells the inn. One stranger's word is a rumour, and nobody acts on it. Then two merchants who dislike the baker swear, each on their own, that the baker did it, and the priest repeats it. In that town the baker is now the murderer: nobody sells to the baker, and the guards watch the shop. The Crow walks by, red to the beggar alone. In the next village, where the beggar and the smith's widow both swear to it, it was the Crow.
- **Rumours travel and blur.** What people know passes from mouth to mouth along the ties between them, fastest in taverns and markets. Names travel well; descriptions fade ("the elf in the blue cloak" becomes "an elf"). Villages, guilds and garrisons remember together.
- **What people hold for true has consequences,** deserved or not. A townsperson who saw a murder calls the guards; a merchant refuses to serve whoever the town calls a murderer; friends of the victim plan revenge.

## Open design questions

- How long a game day and a game month last, which sets the cadence of every plan.
- How heroes are first chosen when a shard starts.
- How far gods may intervene directly, and what it costs them.
- Whether a player can reach the `Prominent` cast in the world's eyes, and what that changes for the mobiles around them.
