//! Commands: the world-changing intents the shard loop applies at tick boundaries (RFC-0008).
//!
//! A [`GameCommand`] is what a player (or, later, the system) asked the world to do. The shard
//! loop (`uo-world`) turns client packets into commands, applies them in arrival order and logs
//! each one with its outcome, so the op-log can answer why a [`Fact`](crate::Fact) happened.
//! Facts are the source of truth for state; commands are the source of truth for causality.
//!
//! Commands address mobiles by [`Serial`] and never carry a Flecs `Entity` id or a network
//! session. Connection plumbing (ping, seed, auth relay) is not a command.

use uo_types::{Direction, Facet, Layer, Point3D, Serial, SkillLock, Stat};

use crate::components::{
    CollectiveRole, CreatureStats, CrisisStage, EssenceProps, MarkKind, MaterialProps, MindTier,
    PetOrder, Stats, StimulusKind, Temper,
};
use crate::snapshot::RelationKind;

/// Where a held item is dropped by [`GameCommand::DropItem`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// On the ground at `pos` in `facet`.
    Ground {
        /// Facet of the tile.
        facet: Facet,
        /// Ground coordinates.
        pos: Point3D,
    },
    /// Inside `container`.
    Container {
        /// Target container serial.
        container: Serial,
        /// Where in the container's gump (`x`, `y`; `z` is 0); `None` leaves the spot to the
        /// shard when it shows the item.
        pos: Option<Point3D>,
    },
    /// Onto `stack`, an item of the same type and hue, which takes the held item's units; the
    /// held item is gone (RFC-0025 §1).
    Stack {
        /// The stack it joins.
        stack: Serial,
    },
}

/// Where a newly created physical claim document is placed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentPlacement {
    /// On the ground at `pos` in `facet`.
    Ground {
        /// Facet of the tile.
        facet: Facet,
        /// Ground coordinates.
        pos: Point3D,
    },
    /// Inside `container` (for example, a strongbox, desk, or backpack).
    Container {
        /// Target container serial.
        container: Serial,
    },
    /// Equipped by `mobile` on `layer`.
    Equipped {
        /// Wearing mobile serial.
        mobile: Serial,
        /// Equipment layer.
        layer: Layer,
    },
}

/// What a new character looks like, as the shard settled it from the creation screen. Logged
/// with its command, so a replay builds the same character whatever the shard's rules are by
/// then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterLook {
    /// Body graphic (sex and race).
    pub body: u16,
    /// Skin hue.
    pub hue: u16,
    /// Strength, dexterity and intelligence.
    pub stats: Stats,
    /// Items the character starts wearing (hair, beard, clothes).
    pub worn: Vec<WornLook>,
    /// Starting skills as `(zero-based skill id, base in tenths)`; every other skill starts at
    /// `0.0` (RFC-0015).
    pub skills: Vec<(u8, u16)>,
}

/// One item a new character starts wearing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WornLook {
    /// Where it is worn.
    pub layer: Layer,
    /// Item graphic.
    pub graphic: u16,
    /// Item hue.
    pub hue: u16,
}

/// Units a trade takes out of one stack (RFC-0026 §4): gold a buyer pays, or wares a seller
/// sells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitsTaken {
    /// The pile.
    pub pile: Serial,
    /// Units taken from it.
    pub amount: u16,
}

/// A new stack a trade puts in a backpack (RFC-0026 §4): wares a buyer gets, or gold a seller
/// is paid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewStack {
    /// Its item type.
    pub item_type: String,
    /// Units in the stack (at least 1).
    pub amount: u16,
    /// Where it lies in the backpack's gump, in gump pixels.
    pub at: Point3D,
}

/// One side of a secure trade (RFC-0030 §1): what a player gives and where the other side's
/// items land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeSide {
    /// The player.
    pub mobile: Serial,
    /// Its backpack, where the other side's items land.
    pub pack: Serial,
    /// The items it gives, each carried by it.
    pub gives: Vec<Serial>,
}

/// What a craft makes (RFC-0028 §3): units of one item type in a container the crafter
/// carries, joining a stack of theirs or making a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemMade {
    /// Its item type.
    pub item_type: String,
    /// How many units: one for a made item, more for smelted ingots.
    pub amount: u16,
    /// The container it goes into.
    pub into: Serial,
    /// A stack of the same type and plain hue the units join, when the shard found one.
    pub joins: Option<Serial>,
    /// Where a new stack lies in that container's gump, in gump pixels.
    pub at: Point3D,
}

/// Physical verb action executed via [`GameCommand::PerformAction`] (RFC-0041 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhysicalAction {
    /// Throws an item or light mobile toward `dest`, emitting `StimulusKind::Kinetic` on landing.
    Throw {
        /// Item or mobile serial being thrown.
        target: Serial,
        /// Requested landing tile.
        dest: Point3D,
    },
    /// Shoves `target` one tile in `direction`, interrupting any active cast.
    Shove {
        /// Mobile serial being shoved.
        target: Serial,
        /// Push direction.
        direction: Direction,
    },
    /// Focused perceptual inspection of `target` within range and line of sight.
    Scrutinize {
        /// Item or mobile serial being inspected.
        target: Serial,
    },
    /// The actor leaps to `dest` over what lies between.
    Leap {
        /// Tile it leaps to; terrain decides the Z.
        dest: Point3D,
    },
    /// The creature `target` turns on the actor, whomever it was fighting.
    Taunt {
        /// Creature serial being provoked.
        target: Serial,
    },
    /// The actor takes hold of `target`, which cannot leave its tile until let go.
    Grapple {
        /// Mobile serial being held.
        target: Serial,
    },
    /// The actor lets go of whom it holds, by choice or out of breath.
    LetGo,
}

/// A world-changing intent, applied at a tick boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameCommand {
    /// A character enters the world as a new player mobile at the shard's spawn point.
    EnterWorld {
        /// Character name shown to other players.
        name: String,
    },
    /// A guest's mobile leaves the world and is despawned with everything it wears, off its
    /// mount first (`EcsrWorld::leave_world`).
    LeaveWorld {
        /// The mobile that leaves.
        mobile: Serial,
    },
    /// A mobile turns to `direction`, or steps that way if it already faces it.
    Move {
        /// The mobile that moves.
        mobile: Serial,
        /// Requested facing or step direction.
        direction: Direction,
        /// Whether the client asked to run.
        running: bool,
    },
    /// An account creates a player character, offline at the shard's spawn point.
    CreateCharacter {
        /// The account that owns it.
        account: u64,
        /// Character slot on that account.
        slot: u8,
        /// Character name shown to other players.
        name: String,
        /// How it looks; `None` keeps the `"Human"` prefab's defaults and wears nothing.
        look: Option<CharacterLook>,
    },
    /// An account deletes one of its characters, offline, with everything it wears.
    DeleteCharacter {
        /// The character.
        mobile: Serial,
    },
    /// A player character comes into the world, where it was when it logged out.
    LogIn {
        /// The character.
        mobile: Serial,
    },
    /// A player character leaves the world and stays saved, offline, where it stood.
    LogOut {
        /// The character.
        mobile: Serial,
    },
    /// A mobile sets which way one of its skills may move (RFC-0015).
    SetSkillLock {
        /// The mobile.
        mobile: Serial,
        /// Zero-based skill id.
        skill: u8,
        /// The new lock.
        lock: SkillLock,
    },
    /// A mobile's skill gains from use (RFC-0015 phase 2). The shard rolls whether it gains,
    /// how much and whether a skill set to fall gives way; the command carries those, so a
    /// replay never rolls. The world applies [`crate::Skills::gain`].
    GainSkill {
        /// The mobile.
        mobile: Serial,
        /// Zero-based skill id.
        skill: u8,
        /// Tenths gained: 1 to 4 below `10.0`, else 1.
        amount: u16,
        /// Whether the first skill set to fall gives up `amount` first.
        lower: bool,
    },
    /// The arrow beside a stat in a player's status gump was changed (RFC-0015 §5).
    SetStatLock {
        /// The mobile.
        mobile: Serial,
        /// The stat.
        stat: Stat,
        /// The new lock.
        lock: SkillLock,
    },
    /// A mobile's stat gains a point from the use of a skill (RFC-0015 phase 2). The shard
    /// rolls it and whether another stat set to fall gives way; the world applies
    /// [`crate::Stats::gain`].
    GainStat {
        /// The mobile.
        mobile: Serial,
        /// The stat that rises.
        stat: Stat,
        /// Whether another stat set to fall gives up a point first, even under the cap.
        atrophy: bool,
    },
    /// The shard spawns a creature it plays by itself (RFC-0019). The spawn rule already chose
    /// the tile (Z included), so a replay puts it in the same place whatever terrain it has.
    SpawnCreature {
        /// Name shown when the creature is clicked.
        name: String,
        /// Body graphic.
        body: u16,
        /// Body hue.
        hue: u16,
        /// Facet it appears in.
        facet: Facet,
        /// Tile it appears on.
        at: Point3D,
        /// Tile it wanders around.
        home: Point3D,
        /// How far from `home` it wanders, in tiles.
        range: u8,
        /// How it reacts to a player coming near (RFC-0020).
        temper: Temper,
        /// Its hits, attributes, damage and skills from its rule (RFC-0023 §11); `None` keeps
        /// the defaults (100 hits, fists, no skills), as for creatures logged before.
        stats: Option<CreatureStats>,
    },
    /// The shard spawns a person it plays (RFC-0026): a creature that wanders around `home`
    /// like a calm one, wears `outfit`, and is invulnerable. The spawn rule already chose the
    /// tile.
    SpawnNpc {
        /// Name shown when the person is clicked, title included (`"Ada the banker"`).
        name: String,
        /// Body graphic (`0x0190` a man, `0x0191` a woman).
        body: u16,
        /// Skin hue.
        hue: u16,
        /// Facet it appears in.
        facet: Facet,
        /// Tile it appears on.
        at: Point3D,
        /// Tile it wanders around.
        home: Point3D,
        /// How far from `home` it wanders, in tiles.
        range: u8,
        /// What it wears, one item a layer.
        outfit: Vec<WornLook>,
    },
    /// A player buys from a vendor (RFC-0026 §4): the units in `paid` leave its gold piles and
    /// the stacks in `wares` go into `into`, its backpack, all or nothing. The shard already
    /// priced the order, chose the piles and the spots, so a replay neither prices nor looks.
    Buy {
        /// The player.
        buyer: Serial,
        /// The vendor it buys from.
        vendor: Serial,
        /// Gold it pays, pile by pile.
        paid: Vec<UnitsTaken>,
        /// The container the wares go into.
        into: Serial,
        /// What it gets.
        wares: Vec<NewStack>,
    },
    /// A player sells to a vendor (RFC-0026 §6): the units in `sold` leave its stacks and the
    /// gold in `paid` goes into `into`, its backpack, all or nothing. The shard already chose
    /// what the vendor takes, priced it and picked the spots.
    Sell {
        /// The player.
        seller: Serial,
        /// The vendor it sells to.
        vendor: Serial,
        /// What it sells, stack by stack.
        sold: Vec<UnitsTaken>,
        /// The container the gold goes into.
        into: Serial,
        /// The gold it gets.
        paid: Vec<NewStack>,
    },
    /// Two players complete a secure trade (RFC-0030 §1): each side's items go into the other
    /// side's backpack, all or nothing. The offers lived in the shard's sessions; only the
    /// exchange both accepted is a world change.
    Trade {
        /// The player who opened the trade.
        first: TradeSide,
        /// Its partner.
        second: TradeSide,
    },
    /// A player crafts (RFC-0028 §3): `used` units leave its piles, and on a success `made`
    /// is a new item in a container it carries. On a failure `made` is `None` and `used` is
    /// what it lost. The shard rolled the craft and picked the piles and the spot.
    Craft {
        /// The crafter.
        mobile: Serial,
        /// Resources it uses up, pile by pile.
        used: Vec<UnitsTaken>,
        /// What it makes, if the craft succeeded.
        made: Option<ItemMade>,
    },
    /// A player gathers a resource into its backpack (RFC-0028 §2): ore it mined or logs it
    /// chopped. The shard already checked the tile, the bank and the skill, and picked the
    /// stack the units join (or the spot of a new one), so a replay neither looks nor rolls.
    Gather {
        /// The player.
        mobile: Serial,
        /// The resource's item type.
        item_type: String,
        /// Units gathered (at least 1).
        amount: u16,
        /// The container they go into, its backpack.
        into: Serial,
        /// The stack they join, if any.
        joins: Option<Serial>,
        /// Where a new stack lies in the container's gump, in gump pixels.
        at: Point3D,
    },
    /// The shard defines an item type, or redefines it, from its configuration (RFC-0021).
    /// Every item of the type shares its name, graphic, hue and weight.
    DefineItemType {
        /// Type name, the prefab's name (letters, digits and underscores).
        item_type: String,
        /// Name shown when an item of the type is clicked.
        name: String,
        /// Item graphic.
        graphic: u16,
        /// Hue its items have unless they set their own.
        hue: u16,
        /// Weight of one unit, in stones.
        weight: u16,
    },
    /// The shard places an item of a defined type on the ground (RFC-0021). The placement rule
    /// already chose the tile (Z included), so a replay puts it in the same place.
    SpawnItem {
        /// Its type.
        item_type: String,
        /// Facet it lies in.
        facet: Facet,
        /// Tile it lies on.
        at: Point3D,
        /// Units in the stack (at least 1).
        amount: u16,
        /// Hue, when it differs from its type's.
        hue: Option<u16>,
    },
    /// The shard gives `mobile` a new item to wear at a free `layer`: a backpack for a
    /// character made before characters had one. Refused when the layer is taken.
    GiveWornItem {
        /// The mobile that wears it.
        mobile: Serial,
        /// Where it is worn.
        layer: Layer,
        /// Item graphic.
        graphic: u16,
        /// Item hue.
        hue: u16,
    },
    /// A mobile enters or leaves war mode.
    SetWarMode {
        /// The mobile whose war mode changes.
        mobile: Serial,
        /// The requested war mode.
        war_mode: bool,
    },
    /// A mobile picks the mobile it fights, its combatant, or stops fighting with `None`
    /// (RFC-0023).
    Attack {
        /// The mobile that attacks.
        mobile: Serial,
        /// Its new combatant, or `None` to clear it.
        target: Option<Serial>,
    },
    /// A blow that lands: `defender` loses `damage` hits (RFC-0023). The combat planner rolls
    /// the damage; the command carries it, so a replay never rolls.
    Strike {
        /// Who strikes.
        attacker: Serial,
        /// Who is struck.
        defender: Serial,
        /// Hits taken.
        damage: u16,
    },
    /// A ghost comes back to life near an ankh (RFC-0023): its living body returns and its
    /// hits are set to a tenth of the maximum.
    Resurrect {
        /// The ghost.
        mobile: Serial,
    },
    /// A mobile is moved at once to `to` on `facet`, as a teleporter in the world does
    /// (RFC-0024 §5).
    Teleport {
        /// The mobile that is moved.
        mobile: Serial,
        /// Facet it arrives in.
        facet: Facet,
        /// Where it arrives.
        to: Point3D,
    },
    /// A mobile gets back hits, stamina and mana with time (regeneration, RFC-0023 §7). The
    /// regeneration planner times the gains; the command carries them, each capped at its
    /// pool's max. Refused for a ghost or someone knocked out.
    Regenerate {
        /// Who regenerates.
        mobile: Serial,
        /// Hits gained.
        hits: u16,
        /// Stamina gained.
        stam: u16,
        /// Mana gained.
        mana: u16,
    },
    /// A mobile spends stamina: walking while it carries more than it can (RFC-0025 §2). The
    /// planner works out the loss from the weight; the command carries it, floored at 0.
    /// Refused for a ghost.
    Tire {
        /// Who tires.
        mobile: Serial,
        /// Stamina spent.
        stam: u16,
    },
    /// `mobile` uses up one unit of `item`: a bandage applied, a potion drunk, food eaten
    /// (basic parity front 8). A stack loses one; the last unit is despawned. The shard checks
    /// that the item is in the mobile's reach before it asks.
    ConsumeItem {
        /// Who uses it.
        mobile: Serial,
        /// What is used up.
        item: Serial,
    },
    /// `mobile` drinks one unit of the miasma antidote `item`, which keeps the witch's miasma off
    /// it until `until_tick` (RFC-0033 §7 front 15; the shard's rule for how long). The bottle
    /// and what it does are one command, so no refusal takes one without the other. An earlier
    /// antidote that lasts longer keeps its own tick. The shard checks that the item is an
    /// antidote in the mobile's reach before it asks. Refused when `mobile` cannot act (ghost,
    /// downed or dead for good) or `item` cannot be used up.
    DrinkMiasmaAntidote {
        /// Who drinks.
        mobile: Serial,
        /// The bottles.
        item: Serial,
        /// First tick on which it no longer protects.
        until_tick: u64,
    },
    /// `actor` poisons `mobile` at `level` (`0` Lesser to `4` Lethal, basic parity front 12): a
    /// poison potion drunk (`actor` is `mobile`), a poisonous bite. Refused for a ghost, for a
    /// level past Lethal, and when a poison as strong or stronger is already working (ModernUO
    /// `Mobile.ApplyPoison`).
    Poison {
        /// Who poisons: the drinker, the biting creature.
        actor: Serial,
        /// Who is poisoned.
        mobile: Serial,
        /// How strong the poison is.
        level: u8,
    },
    /// The poison in `mobile` hurts it for `damage` hits (basic parity front 12). The poison
    /// planner times and rolls the damage; the command carries it, so a replay never rolls. A
    /// dose that leaves no hits kills, or knocks an explorer out as a blow would (RFC-0043 §3).
    /// Refused when `mobile` is not poisoned.
    PoisonDamage {
        /// Who is hurt.
        mobile: Serial,
        /// Hits taken.
        damage: u16,
        /// Who poisoned it, if known: the cause of an explorer's last fall.
        source: Option<Serial>,
    },
    /// `actor` takes the poison out of `mobile`: a cure potion, a bandage, the poison wearing
    /// off by itself (`actor` is `mobile`). The shard rolled whether the cure works. Refused
    /// when `mobile` is not poisoned or `actor` is a ghost or knocked out.
    CurePoison {
        /// Who cures.
        actor: Serial,
        /// Who is cured.
        mobile: Serial,
    },
    /// `mobile` becomes an explorer (RFC-0033 §6): from now on a lethal blow knocks it out
    /// instead of killing it, until its knockout charges run out. The shard enlists the
    /// characters that enter Rafdonia. Refused for a ghost, a mobile dead for good, or one
    /// already enlisted.
    EnlistExplorer {
        /// Who enlists.
        mobile: Serial,
    },
    /// `explorer` restores up to `amount` soul power, clamped to its `soul_power_max` (RFC-0033
    /// §3.1, §7 front 15). Refused when the mobile is not an explorer, cannot act (ghost, downed
    /// or dead for good), or its soul power is already full.
    RestoreSoulPower {
        /// The explorer.
        explorer: Serial,
        /// Soul power points requested (capped at `soul_power_max`).
        amount: u16,
    },
    /// `mobile` falls (RFC-0033 §6.1): with a knockout charge left it spends one and lies
    /// `Downed` until `wake_tick` (the shard's rule: now + [`DOWNED_TICKS`]); with none it dies
    /// for good, `attacker` recorded as its killer. Refused for a ghost, a mobile already down
    /// or dead for good, or a `wake_tick` in the past.
    ///
    /// [`DOWNED_TICKS`]: crate::components::DOWNED_TICKS
    KnockoutMobile {
        /// Who falls.
        mobile: Serial,
        /// Who felled it, or `None` when nobody did.
        attacker: Option<Serial>,
        /// First tick it may wake by itself.
        wake_tick: u64,
    },
    /// `rescuer` gets the downed `mobile` back on its feet, or it wakes by itself (`rescuer` is
    /// `mobile`) once its wake tick has come (RFC-0033 §6.1). Refused when `mobile` is not
    /// down or `rescuer` cannot act.
    ReviveDowned {
        /// Who gets up.
        mobile: Serial,
        /// Who revives it (itself when it wakes).
        rescuer: Serial,
    },
    /// `attacker` executes the downed `victim` (RFC-0033 §6.1): exactly one knockout charge is
    /// drained and nobody may execute the victim again for [`EXECUTE_COOLDOWN_TICKS`]; a victim
    /// with no charge left dies for good. The interruptible cast before it is the shard's.
    /// Refused while the victim's cooldown runs, or when it is not down.
    ///
    /// [`EXECUTE_COOLDOWN_TICKS`]: crate::components::EXECUTE_COOLDOWN_TICKS
    ExecuteDowned {
        /// Who executes.
        attacker: Serial,
        /// Who is executed.
        victim: Serial,
    },
    /// `mobile` gets one knockout charge back (RFC-0033 §6.2): a night at an inn
    /// (`cost_stones` 0, nothing `paid`) or the temple's fee in magic stones, taken from the
    /// `paid` piles it carries. Refused when it holds every charge or cannot act, or when the
    /// fee is not [`temple_fee`] of its earlier temple recoveries or the piles do not add up
    /// to it in magic stones.
    ///
    /// [`temple_fee`]: crate::components::temple_fee
    RecoverKnockoutCharge {
        /// Who recovers.
        mobile: Serial,
        /// Magic stones paid for it.
        cost_stones: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// `explorer` kills its first `species_prefab` and earns `xp_awarded` (RFC-0033 §3.2).
    /// Refused when that first kill is already recorded or no prefab has that name.
    RecordFirstKill {
        /// The explorer.
        explorer: Serial,
        /// The species: the prefab its creatures share.
        species_prefab: String,
        /// Experience earned.
        xp_awarded: u32,
    },
    /// `explorer` kills one more `species_prefab` (RFC-0033 §3.1): the count the drop
    /// resonance curve and the bestiary read. Refused when no prefab has that name.
    CountSpeciesKill {
        /// The explorer.
        explorer: Serial,
        /// The species: the prefab its creatures share.
        species_prefab: String,
    },
    /// `explorer` accomplishes the achievement `achievement_id` and earns `xp_awarded`
    /// (RFC-0033 §3.2). Which achievements exist and whether one was already earned are the
    /// shard's rules.
    AwardAchievement {
        /// The explorer.
        explorer: Serial,
        /// Which achievement.
        achievement_id: u16,
        /// Experience earned.
        xp_awarded: u32,
    },
    /// Opens Labyrinth cycle `cycle_id` now (RFC-0033 §2.2): the Blue portal at `blue_at` and
    /// the Red one at `red_at` on `plaza`, both onto the first floor, on the RFC's schedule.
    /// Refused while a cycle runs or when `cycle_id` is not after every earlier cycle.
    StartLabyrinthCycle {
        /// Which cycle.
        cycle_id: u64,
        /// The Dimensional Plaza's facet.
        plaza: Facet,
        /// Where the Blue portal stands.
        blue_at: Point3D,
        /// Where the Red portal stands.
        red_at: Point3D,
    },
    /// Opens or closes `portal`, as the shard does on its ticks (RFC-0033 §2.2). Refused
    /// when it is not a portal or already in that state.
    SetPortalState {
        /// The portal.
        portal: Serial,
        /// Whether it opens.
        open: bool,
    },
    /// A way down to the second floor stands at `at` on the first floor, for the running
    /// cycle (RFC-0033 §2.2): it opens [`crate::DESCENT_OPENS_TICKS`] into the cycle and closes
    /// with the first floor. Refused with no cycle running or when `at` lies off the floor.
    StandDescent {
        /// Where it stands, on the first floor.
        at: Point3D,
    },
    /// `mobile` walks through the open `portal` and arrives at `dest_pos` on the floor it
    /// leads to; through a plaza portal it enters the running cycle (RFC-0033 §2.2). The
    /// arrival spot is the shard's draw, carried so a replay never draws.
    EnterPortal {
        /// Who enters.
        mobile: Serial,
        /// The portal.
        portal: Serial,
        /// Where it arrives.
        dest_pos: Point3D,
    },
    /// The floor on `facet` closes now: every player on it goes to `to_pos` on
    /// `to_facet` and leaves the cycle; the first floor's close ends the cycle (RFC-0033
    /// §2.2). Refused before the floor's expulsion tick.
    ExpelFloor {
        /// The floor.
        facet: Facet,
        /// Where the expelled go: Rafdonia's facet.
        to_facet: Facet,
        /// And the tile: the Dimensional Plaza.
        to_pos: Point3D,
    },
    /// The explorer `explorer` offers `cost_stones` magic stones (the units `paid`) at the
    /// floor's monument and a rift opens at `at` (RFC-0033 §1). Refused outside the running
    /// cycle or a floor, while a rift stands open, or when `paid` is not exactly the cost. The
    /// way out of the last rift goes (RFC-0043 §6).
    OpenRift {
        /// Who offers.
        explorer: Serial,
        /// Where the rift stands, on the explorer's floor.
        at: Point3D,
        /// Magic stones offered.
        cost_stones: u32,
        /// The magic stone piles it offers and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// The rift `portal` closes: its guardian fell (RFC-0033 §1). Refused for anything else.
    CloseRift {
        /// The rift.
        portal: Serial,
    },
    /// The way out of the rift whose guardian fell opens on the floor on `facet` (RFC-0043 §6):
    /// a portal at `at`, and at `far_end` its other end, which lets nobody in. Refused outside
    /// a running cycle or a floor, and while a rift stands open.
    OpenRiftExit {
        /// The floor.
        facet: Facet,
        /// Where the way out stands, inside the rift's place.
        at: Point3D,
        /// Where its other end stands.
        far_end: Point3D,
    },
    /// Defines essence kind `name`, the prefab its drops share (RFC-0033 §3.1). Refused for a
    /// bad name or grade.
    DefineEssence {
        /// The kind's prefab name (`Essence_Goblin_Green`).
        name: String,
        /// What it grants.
        props: EssenceProps,
        /// The art a drop shows.
        graphic: u16,
        /// Its hue.
        hue: u16,
    },
    /// Defines `item_type`, an item type of magic stones of `grade` (RFC-0033 §3.1): the
    /// stones creatures leave and the temple and the Crown take, counted by the unit. Refused
    /// for a bad name or grade.
    DefineMagicStone {
        /// Type name.
        item_type: String,
        /// Name shown when a pile is clicked.
        name: String,
        /// Item graphic.
        graphic: u16,
        /// Hue.
        hue: u16,
        /// Weight of one unit, in stones.
        weight: u16,
        /// Grade, 9 (the lowest) to 1.
        grade: u8,
    },
    /// Lays an essence of kind `prefab` at `pos` of `facet`, fading at `expires_tick`
    /// (RFC-0033 §3.2): what a creature leaves when the drop curve says so.
    SpawnEssenceDrop {
        /// The essence kind.
        prefab: String,
        /// The facet.
        facet: Facet,
        /// The tile.
        pos: Point3D,
        /// Tick it fades.
        expires_tick: u64,
    },
    /// The essence `essence` fades: it lies on the ground and its time is up (RFC-0033 §3.3).
    /// Refused before its tick, and for one that is not on the ground: held, carried, in a
    /// corpse or absorbed, it does not fade.
    FadeEssence {
        /// The essence.
        essence: Serial,
    },
    /// `explorer` absorbs the essence on the ground (RFC-0033 §3.1). Refused when every
    /// essence place is taken or its soul power is short.
    AbsorbEssence {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
    },
    /// `explorer` tames the essence it holds by `delta` (RFC-0033 §3.1). The shard works out
    /// the step from the Essence Taming skill; the command carries it.
    AdvanceEssenceTaming {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
        /// Taming gained.
        delta: u16,
    },
    /// A temple takes the essence out of `explorer` and destroys it (RFC-0043 §1), for a fee in
    /// magic stones taken from the `paid` piles it carries. Refused when it cannot act or does
    /// not hold the essence, or when the fee is not [`temple_fee`] of the essences the temple
    /// took from it before or the piles do not add up to it in magic stones.
    ///
    /// [`temple_fee`]: crate::components::temple_fee
    RemoveEssence {
        /// The explorer.
        explorer: Serial,
        /// The essence.
        essence: Serial,
        /// Magic stones paid for it.
        temple_fee: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// The polity `polity` assesses the explorer `resident` its annual tax of `amount` magic
    /// stones, added to what it owes (RFC-0033 §9). The shard counts the residence years.
    /// Refused when `polity` is no polity, `resident` no explorer, or `amount` is 0.
    AssessAnnualTax {
        /// The collective that taxes.
        polity: Serial,
        /// The explorer taxed.
        resident: Serial,
        /// Magic stones added to the debt.
        amount: u32,
    },
    /// `resident` pays `amount` of its tax to `polity` with the magic stone units `paid`
    /// (RFC-0033 §9). Refused when it owes less, or `paid` is not exactly `amount` stones it
    /// carries.
    PayTax {
        /// The payer.
        resident: Serial,
        /// The collective paid.
        polity: Serial,
        /// Magic stones paid.
        amount: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// A blacksmith mends the metal `item` that `mobile` wears or carries (RFC-0043 §4): all its
    /// integrity comes back for `cost_stones` magic stones, taken from the `paid` piles. Refused
    /// when `mobile` cannot act or does not carry it, it is not metal or has lost nothing, or
    /// the price is not [`repair_fee`] of what it lost or the piles do not add up to it.
    ///
    /// [`repair_fee`]: crate::components::repair_fee
    RepairGear {
        /// Whose gear it is, who pays.
        mobile: Serial,
        /// The gear.
        item: Serial,
        /// Magic stones paid for it.
        cost_stones: u32,
        /// The magic stone piles it pays with and the units taken from each.
        paid: Vec<UnitsTaken>,
    },
    /// `explorer` casts active slot `active_slot` (`0..4`) of absorbed `essence` against
    /// optional `target` (self when `None` for utility essences) (RFC-0033 §3.1).
    CastEssenceActive {
        /// The explorer casting the essence active.
        explorer: Serial,
        /// The absorbed essence serial.
        essence: Serial,
        /// Active slot index (`0..4`) into `EssenceProps::active_ids`.
        active_slot: u8,
        /// Target mobile serial (`None` targets self for utility essences).
        target: Option<Serial>,
        /// Taming progress gained on cast.
        taming_delta: u16,
    },
    /// The shard makes `item` a fragment stone holding `charges` readings that each reach
    /// `lookback_ticks` back (RFC-0033 §3.1): a new stone, or one recharged. Refused for
    /// anything that is not an item.
    ChargeFragmentStone {
        /// The stone.
        item: Serial,
        /// Readings it holds.
        charges: u8,
        /// How far back a reading reaches, in ticks.
        lookback_ticks: u64,
    },
    /// `mobile` reads the past with the fragment stone `stone` it carries, from `target_tick`
    /// to the tick of the reading, within `radius` tiles of where it stands (RFC-0033 §3.2):
    /// one charge is spent. The shard reads what the stone shows from the op-log; it changes
    /// nothing in the world. Refused when the stone is spent or `target_tick` lies beyond its
    /// reach back.
    InspectFragmentStone {
        /// The reader.
        mobile: Serial,
        /// The fragment stone.
        stone: Serial,
        /// The oldest tick read.
        target_tick: u64,
        /// Tiles around the reader the reading covers.
        radius: u16,
    },
    /// `patient` gets back hits, stamina and mana from something `actor` did: a bandage
    /// applied, a potion drunk (basic parity front 8). The shard rolled the amounts; the command
    /// carries them, each capped at its pool's max, so a replay never rolls. Refused when
    /// either is a ghost or knocked out.
    Restore {
        /// Who heals: the healer, or the drinker for a potion.
        actor: Serial,
        /// Who gets the points back.
        patient: Serial,
        /// Hits restored.
        hits: u16,
        /// Stamina restored.
        stam: u16,
        /// Mana restored.
        mana: u16,
    },
    /// `mobile` eats one unit of `item` (basic parity front 8): it is `fill` less hungry, up
    /// to full, and gets `stam` stamina back. The shard knows how filling the food is and
    /// rolled the stamina; refused for a ghost, someone knocked out or a mobile already full.
    Eat {
        /// Who eats.
        mobile: Serial,
        /// The food, one unit of which is used up.
        item: Serial,
        /// How much less hungry it gets.
        fill: u8,
        /// Stamina it gets back.
        stam: u16,
    },
    /// `mobile` grows one step hungrier with time (ModernUO's food decay, basic parity front
    /// 8). Refused once it is starving.
    GrowHungry {
        /// Who grows hungry.
        mobile: Serial,
    },
    /// `mobile` hides itself from sight (the Hiding skill, basic parity front 8), able to
    /// take `stealth_steps` steps before it shows itself. The shard rolled the skill; this
    /// also leaves war mode. Refused for a ghost.
    Hide {
        /// Who hides.
        mobile: Serial,
        /// Steps it may take while hidden.
        stealth_steps: u16,
    },
    /// `mobile` shows itself again: it moved, fought or used something. Refused when it was
    /// not hidden.
    Reveal {
        /// Who shows itself.
        mobile: Serial,
    },
    /// A corpse decays: it and everything in it are despawned (RFC-0023). So does a fixture the
    /// shard laid and takes back, a thing of `FIXED_WEIGHT`: an ore vein whose cycle is over
    /// (RFC-0044).
    DecayCorpse {
        /// The corpse or the fixture.
        item: Serial,
    },
    /// The shard puts a new item of a defined type into a container: loot in a creature's
    /// corpse (RFC-0023 §8). The loot roll already chose the amount and the spot in the gump,
    /// so a replay puts the same item in the same place without rolling.
    SpawnItemIn {
        /// Its type.
        item_type: String,
        /// The container it goes into.
        container: Serial,
        /// Where it lies in the container's gump, in gump pixels.
        at: Point3D,
        /// Units in the stack (at least 1).
        amount: u16,
        /// Hue, when it differs from its type's.
        hue: Option<u16>,
    },
    /// A mobile's murder count goes up by one (RFC-0027): `victim` died while `murderer`'s
    /// criminal aggression on it was fresh, and the victim reports it. The law planner decides
    /// who counts; the command carries the result, so a replay never re-decides.
    CountMurder {
        /// Who gets the count.
        murderer: Serial,
        /// Who died.
        victim: Serial,
    },
    /// A creature leaves the world for good, with everything it wears (RFC-0027): a guard
    /// dismissed after its work, so it leaves no corpse.
    DespawnCreature {
        /// The creature.
        mobile: Serial,
    },
    /// `tamer` becomes the master of `creature` (RFC-0032 §2): Animal Taming succeeded, so
    /// the creature drops its fight and follows its new master. The shard rolled the skill;
    /// the command carries the result.
    Tame {
        /// Who tamed it.
        tamer: Serial,
        /// The creature tamed.
        creature: Serial,
    },
    /// `master` gives its pet `pet` a standing order by speech (RFC-0032 §3). An `Attack`
    /// order also makes the target the pet's combatant, and `Stop` ends its fight. Refused
    /// when `pet` is not `master`'s.
    OrderPet {
        /// Who orders.
        master: Serial,
        /// The pet ordered.
        pet: Serial,
        /// The order.
        order: PetOrder,
    },
    /// `master` releases its pet `pet`, which turns wild (RFC-0032 §3). Refused when `pet` is
    /// not `master`'s.
    ReleasePet {
        /// Who releases it.
        master: Serial,
        /// The pet released.
        pet: Serial,
    },
    /// `rider` mounts its pet `mount` (RFC-0032 §4) and wears the mount item. Refused unless
    /// `mount` is a living, rideable pet of the living `rider` and neither already rides.
    Mount {
        /// Who mounts.
        rider: Serial,
        /// The pet ridden.
        mount: Serial,
    },
    /// `rider` gets off its mount, which stands on the rider's tile (RFC-0032 §4).
    Dismount {
        /// Who dismounts.
        rider: Serial,
    },
    /// Spawns a Mirror Spirit entity at congruent coordinates `at` in `mirror_facet` (RFC-0006 B4).
    SpawnMirrorSpirit {
        /// Spirit name shown on click/inspection.
        name: String,
        /// UO body graphic ID (e.g., `0x003A` wisp, `0x001A` shade).
        body: u16,
        /// Material facet mirrored by this spirit.
        material_facet: Facet,
        /// Congruent mirror facet inhabited by this spirit.
        mirror_facet: Facet,
        /// Congruent coordinates in `mirror_facet`.
        at: Point3D,
        /// Initial UO palette hue shift.
        phase_hue: u16,
        /// Coupling strength (`0..=1000`).
        anchor_strength: u16,
    },
    /// Adds a symmetric `EntangledWith` pair between two entities (refusing self-entanglement).
    EntangleEntities {
        /// First entity serial.
        a: Serial,
        /// Second entity serial.
        b: Serial,
    },
    /// Removes a symmetric `EntangledWith` pair between two entities.
    SeverEntanglement {
        /// First entity serial.
        a: Serial,
        /// Second entity serial.
        b: Serial,
    },
    /// Propagates a material perturbation across `EntangledWith` mirror spirits.
    PerturbMirror {
        /// Material anchor (or spirit) serial where the perturbation originates.
        anchor: Serial,
        /// Perturbation intensity.
        intensity: u16,
        /// Diegetic causal reason recorded in the op-log.
        reason: String,
    },
    /// Steps deterministic resonance decay and phase updates across all mirror spirits.
    StepMirrorPhase {
        /// Resonance decay applied per step to non-ruptured spirits.
        decay: u16,
    },
    /// Applies a physical stimulus to a tile/radius or target entity (`CommandKind` 140).
    ApplyStimulus {
        /// Facet of the stimulus.
        facet: Facet,
        /// Center tile.
        at: Point3D,
        /// Chebyshev radius in tiles (`0` = single tile).
        radius: u16,
        /// Optional specific target serial (when `None`, affects entities within `radius` of `at`).
        target: Option<Serial>,
        /// Stimulus kind.
        kind: StimulusKind,
        /// Base intensity (`0..=1000`).
        intensity: u16,
        /// Simulation tick for any forensic mark timestamps.
        tick: u64,
    },
    /// Advances deterministic material chemistry by one simulation tick (`CommandKind` 141).
    StepChemistryTick {
        /// Current simulation tick.
        tick: u64,
    },
    /// Places or strengthens a forensic ground mark on a tile (`CommandKind` 142).
    PlaceTerrainMark {
        /// Facet of the tile.
        facet: Facet,
        /// Tile coordinates.
        at: Point3D,
        /// Mark kind.
        mark_kind: MarkKind,
        /// Intensity (`0..=1000`).
        intensity: u16,
        /// Simulation tick when placed.
        created_tick: u64,
        /// Ticks until decay (`0` = permanent scar).
        decay_ticks: u64,
    },
    /// Defines or redefines a material prefab with inheritable `MaterialProps` (`CommandKind` 143).
    DefineMaterialPrefab {
        /// Prefab name (letters, digits, underscores).
        name: String,
        /// Display name.
        display_name: String,
        /// UO item graphic.
        graphic: u16,
        /// UO hue.
        hue: u16,
        /// Weight in stones.
        weight: u16,
        /// Inheritable orthogonal material properties.
        props: MaterialProps,
    },
    /// Spawns a first-class flat-ontology collective entity (guild, village, cult, market, polity).
    SpawnCollective {
        /// Display name of the collective.
        name: String,
        /// Kind classification (e.g., `"guild"`, `"village"`, `"polity"`).
        kind: String,
    },
    /// Spawns a first-class crisis entity (invasion, miasma, plague, succession war).
    SpawnCrisis {
        /// Display name of the crisis.
        name: String,
        /// Optional facet where the crisis is centered.
        facet: Option<Facet>,
        /// Epicenter tile.
        center: Point3D,
        /// Affected tile radius.
        radius: u16,
        /// Initial severity/intensity.
        intensity: u16,
        /// Initial lifecycle stage.
        stage: CrisisStage,
    },
    /// Sets or updates a social/economic relationship edge between two serialised entities.
    SetSocialRelation {
        /// Entity holding the relationship.
        subject: Serial,
        /// Target entity.
        target: Serial,
        /// Relationship kind and optional payload.
        relation: SocialRelation,
    },
    /// Removes a social/economic relationship edge between two serialised entities.
    RemoveSocialRelation {
        /// Entity holding the relationship.
        subject: Serial,
        /// Target entity.
        target: Serial,
        /// Relationship kind to remove.
        kind: RelationKind,
    },
    /// Transitions a crisis entity's lifecycle stage and optional intensity.
    SetCrisisStage {
        /// Crisis entity serial.
        crisis: Serial,
        /// New lifecycle stage.
        stage: CrisisStage,
        /// Optional updated intensity.
        intensity: Option<u16>,
    },
    /// Recomputes cached aggregates (`cohesion`, `wealth`, `reputation`, `threat`, `morale`,
    /// `member_count`) on a collective entity from the live relation graph.
    RecomputeCollectiveAggregates {
        /// Collective entity serial.
        collective: Serial,
    },
    /// Assigns or initializes a [`Mind`](crate::Mind) component on an entity (`CommandKind = 150`).
    AssignMind {
        /// Entity serial (mobile, collective, or crisis).
        mobile: Serial,
        /// Assigned agency tier.
        tier: MindTier,
        /// Initial per-window model call budget.
        budget: u16,
        /// Tick when the next cadence wake is due.
        plan_due_tick: u64,
    },
    /// Promotes or demotes an entity's [`MindTier`] with an auditable reason and diegetic
    /// signifier (`CommandKind = 151`).
    SetMindTier {
        /// Entity serial.
        mobile: Serial,
        /// New agency tier.
        new_tier: MindTier,
        /// Legible explanation of the promotion or demotion.
        reason: String,
        /// In-world signifier (proclamation, title, rumor).
        diegetic_signifier: String,
    },
    /// Executes a mind-chosen action grounded at `based_on_tick` with its full [`CausalRecord`]
    /// (`CommandKind = 152`).
    MindAct {
        /// Acting entity serial.
        mobile: Serial,
        /// Tick of the `ObservationDigest` this decision was made from.
        based_on_tick: u64,
        /// Chosen world action.
        action: MindAction,
        /// Legible causal record for audit and chronicling.
        cause: CausalRecord,
    },
    /// Materializes a physical readable UO chronicle item (`chronicle_book`) in the world
    /// (`CommandKind = 153`).
    RecordChronicle {
        /// Chronicler entity serial.
        chronicler: Serial,
        /// Facet where the chronicle item appears.
        facet: Facet,
        /// Tile where the chronicle item is placed.
        at: Point3D,
        /// Chronicle heading.
        title: String,
        /// Diegetic RP chronicle prose.
        body: String,
        /// Source op-log row id (`ops.id`).
        source_op_id: i64,
    },
    /// Sets a mobile's [`BodyScale`](crate::BodyScale) percentage, clamped to `50..=250`
    /// (`CommandKind = 350`, RFC-0041 §1).
    SetBodyScale {
        /// Mobile whose scale changes.
        mobile: Serial,
        /// Requested scale percentage (clamped to `50..=250`).
        scale_pct: u16,
    },
    /// Performs a universal physical verb (`Throw`, `Shove`, `Scrutinize`)
    /// (`CommandKind = 351`, RFC-0041 §3).
    PerformAction {
        /// Acting mobile serial.
        actor: Serial,
        /// Physical maneuver requested.
        action: PhysicalAction,
    },
    /// A mobile lifts an item onto its cursor (`0x07`).
    LiftItem {
        /// Mobile doing the lift.
        mobile: Serial,
        /// Item being lifted.
        item: Serial,
        /// Units lifted from a stack; fewer than it holds splits it (RFC-0025 §1). `None` lifts
        /// it all.
        amount: Option<u16>,
    },
    /// A mobile drops its currently held item on the ground or into a container (`0x08`).
    DropItem {
        /// Mobile doing the drop.
        mobile: Serial,
        /// Item currently held on cursor.
        item: Serial,
        /// Destination ground tile or container.
        target: DropTarget,
    },
    /// The item on `mobile`'s cursor goes back where it was lifted from (a refused drop), or
    /// to the mobile's feet if that place is gone.
    ReturnHeldItem {
        /// Mobile whose cursor is emptied.
        mobile: Serial,
    },
    /// A mobile equips an item onto `wearer` at `layer`.
    EquipItem {
        /// Mobile performing the action.
        mobile: Serial,
        /// Item to equip.
        item: Serial,
        /// Mobile wearing the item.
        wearer: Serial,
        /// Target equipment layer.
        layer: Layer,
    },
    /// An authority issues a physical written claim document, unsealed until [`Self::SealDocument`].
    IssueDocument {
        /// Authority entity issuing the document.
        issuer: Serial,
        /// Optional item-type prefab (e.g. `"deed"`, `"contract"`, `"charter"`).
        prefab: Option<String>,
        /// Display name of the document item.
        name: String,
        /// Entity bearing the obligation, property title, or office.
        subject: Serial,
        /// Entity receiving the benefit of the claim.
        beneficiary: Serial,
        /// Face value of the claim (0 for non-monetary titles/writs).
        obligation_amount: u32,
        /// Human-readable claim label.
        claim_label: String,
        /// Physical placement of the newly issued document.
        placement: DocumentPlacement,
    },
    /// An authority strikes an authentic [`AuthoritySeal`](crate::AuthoritySeal) onto a document.
    SealDocument {
        /// Authority entity striking the seal.
        issuer: Serial,
        /// Document item receiving the seal.
        document: Serial,
    },
    /// A forger fabricates a counterfeit physical claim document with a forged seal.
    ForgeDocument {
        /// Entity forging the document.
        forger: Serial,
        /// Authority entity the counterfeit seal purports to come from.
        purported_issuer: Serial,
        /// Optional item-type prefab (e.g. `"deed"`, `"contract"`, `"charter"`).
        prefab: Option<String>,
        /// Display name of the forged document item.
        name: String,
        /// Entity bearing the purported obligation or title.
        subject: Serial,
        /// Entity receiving the purported benefit.
        beneficiary: Serial,
        /// Purported face value.
        obligation_amount: u32,
        /// Human-readable claim label.
        claim_label: String,
        /// Counterfeit craftsmanship quality (`0..=1000`).
        forged_quality: u16,
        /// Physical placement of the forged document.
        placement: DocumentPlacement,
    },
    /// An actor breaks the wax/authority seal on a physical document.
    BreakSeal {
        /// Entity breaking the seal.
        actor: Serial,
        /// Document whose seal is broken.
        document: Serial,
    },
    /// An actor destroys a physical document item, despawning it and severing `BackedBy` links.
    DestroyDocument {
        /// Entity destroying the document.
        actor: Serial,
        /// Document item to destroy.
        document: Serial,
    },
    /// A verifier audits a physical document against `scrutiny_skill` (causal op-log record).
    VerifyClaim {
        /// Verifying entity (e.g. bailiff).
        verifier: Serial,
        /// Document item being inspected.
        document: Serial,
        /// Inspector's scrutiny skill (`0..=1000`).
        scrutiny_skill: u16,
    },
}

/// Legible causal record attached to every AI/mind decision (`RFC-0006` B5, `RFC-0018` §5).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CausalRecord {
    /// Decision provider identifier (e.g., `"rules"`, `"jev-sim"`).
    pub provider: String,
    /// Pinned provider release name (e.g., `"v1"`, `"jev-1.14.0-sim"`).
    pub release: String,
    /// Prompt/question posed to the provider.
    pub question: String,
    /// Deterministic hash of the `ObservationDigest` read by the provider.
    pub digest_hash: u64,
    /// Calibrated probability distribution in basis points (`0..=10000`), sorted/deterministic.
    pub distribution: Vec<(String, u16)>,
    /// Human-readable summary of why this action was chosen.
    pub summary: String,
    /// In-world signifier visible to players and chroniclers.
    pub diegetic_signifier: String,
}

/// Typed world actions a mind may emit through [`GameCommand::MindAct`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MindAction {
    /// Adjusts the acting mind's opinion of `target` by signed `delta` (clamped to `-1000..=1000`).
    AdjustOpinion {
        /// Target entity serial.
        target: Serial,
        /// Signed opinion delta.
        delta: i16,
    },
    /// Establishes a commercial `TradesWith` relation with `target`.
    SetTrade {
        /// Partner entity serial.
        target: Serial,
    },
    /// Advances a [`Crisis`](crate::Crisis) entity to `stage`.
    AdvanceCrisis {
        /// Crisis entity serial.
        crisis: Serial,
        /// New lifecycle stage.
        stage: CrisisStage,
    },
    /// Makes a diegetic proclamation in the world.
    Proclaim {
        /// Spoken/heralded text.
        text: String,
    },
    /// Adjusts `target`'s renown by signed `delta`.
    AdjustRenown {
        /// Target mind entity serial.
        target: Serial,
        /// Signed renown delta.
        delta: i32,
    },
    /// Takes one turn or step in `direction`.
    StepToward {
        /// Requested facing or step direction.
        direction: Direction,
        /// Whether the mind runs.
        running: bool,
    },
}

/// Typed social/economic relationship update carried by [`GameCommand::SetSocialRelation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SocialRelation {
    /// Acquaintance edge `(Knows, target)`.
    Knows,
    /// Signed opinion score `(Opinion, target)` clamped to `-1000..=1000`.
    Opinion(i16),
    /// Debt/obligation `(Owes, target)` with gold/favor amount.
    Owes(u32),
    /// Commercial tie `(TradesWith, target)`.
    TradesWith,
    /// Collective membership `(CollectiveMember, target)` with role.
    CollectiveMember(CollectiveRole),
    /// Symmetric combat hostility `(HostileTo, target)`.
    HostileTo,
    /// Symmetric alliance `(AlliedWith, target)`.
    AlliedWith,
}

impl SocialRelation {
    /// The [`RelationKind`] of this relation update.
    #[must_use]
    pub const fn kind(self) -> RelationKind {
        match self {
            Self::Knows => RelationKind::Knows,
            Self::Opinion(_) => RelationKind::Opinion,
            Self::Owes(_) => RelationKind::Owes,
            Self::TradesWith => RelationKind::TradesWith,
            Self::CollectiveMember(_) => RelationKind::CollectiveMember,
            Self::HostileTo => RelationKind::HostileTo,
            Self::AlliedWith => RelationKind::AlliedWith,
        }
    }
}

impl GameCommand {
    /// The mobile that issued the command, or `None` when it has none yet
    /// ([`GameCommand::EnterWorld`], [`GameCommand::CreateCharacter`],
    /// [`GameCommand::SpawnCreature`], mirror-world, collective/crisis/chemistry commands, or
    /// shard-defined items, worn items included).
    #[must_use]
    pub const fn actor(&self) -> Option<Serial> {
        match self {
            Self::EnterWorld { .. }
            | Self::CreateCharacter { .. }
            | Self::SpawnCreature { .. }
            | Self::SpawnNpc { .. }
            | Self::DefineItemType { .. }
            | Self::SpawnItem { .. }
            | Self::GiveWornItem { .. }
            | Self::DecayCorpse { .. }
            | Self::DespawnCreature { .. }
            | Self::SpawnItemIn { .. }
            | Self::SpawnMirrorSpirit { .. }
            | Self::EntangleEntities { .. }
            | Self::SeverEntanglement { .. }
            | Self::PerturbMirror { .. }
            | Self::StepMirrorPhase { .. }
            | Self::ApplyStimulus { .. }
            | Self::StepChemistryTick { .. }
            | Self::PlaceTerrainMark { .. }
            | Self::DefineMaterialPrefab { .. }
            | Self::SpawnCollective { .. }
            | Self::SpawnCrisis { .. }
            | Self::SetCrisisStage { .. }
            | Self::RecomputeCollectiveAggregates { .. }
            | Self::StartLabyrinthCycle { .. }
            | Self::SetPortalState { .. }
            | Self::StandDescent { .. }
            | Self::ExpelFloor { .. }
            | Self::DefineEssence { .. }
            | Self::DefineMagicStone { .. }
            | Self::SpawnEssenceDrop { .. }
            | Self::FadeEssence { .. } => None,
            Self::AbsorbEssence { explorer, .. }
            | Self::AdvanceEssenceTaming { explorer, .. }
            | Self::RemoveEssence { explorer, .. }
            | Self::CastEssenceActive { explorer, .. } => Some(*explorer),
            Self::InspectFragmentStone { mobile, .. } => Some(*mobile),
            Self::ChargeFragmentStone { .. } | Self::AssessAnnualTax { .. } => None,
            Self::PayTax { resident, .. } => Some(*resident),
            Self::EnterPortal { mobile, .. } => Some(*mobile),
            Self::OpenRift { explorer, .. } => Some(*explorer),
            Self::CloseRift { .. } | Self::OpenRiftExit { .. } => None,
            Self::SetSocialRelation { subject, .. }
            | Self::RemoveSocialRelation { subject, .. } => {
                if subject.is_mobile() {
                    Some(*subject)
                } else {
                    None
                }
            }
            Self::AssignMind { mobile, .. }
            | Self::SetMindTier { mobile, .. }
            | Self::MindAct { mobile, .. } => {
                if mobile.is_mobile() {
                    Some(*mobile)
                } else {
                    None
                }
            }
            Self::RecordChronicle { chronicler, .. } => {
                if chronicler.is_mobile() {
                    Some(*chronicler)
                } else {
                    None
                }
            }
            Self::LeaveWorld { mobile }
            | Self::DeleteCharacter { mobile }
            | Self::LogIn { mobile }
            | Self::LogOut { mobile }
            | Self::Move { mobile, .. }
            | Self::SetSkillLock { mobile, .. }
            | Self::GainSkill { mobile, .. }
            | Self::GainStat { mobile, .. }
            | Self::SetStatLock { mobile, .. }
            | Self::SetWarMode { mobile, .. }
            | Self::SetBodyScale { mobile, .. }
            | Self::Attack { mobile, .. }
            | Self::Resurrect { mobile }
            | Self::Teleport { mobile, .. }
            | Self::Regenerate { mobile, .. }
            | Self::Tire { mobile, .. }
            | Self::ConsumeItem { mobile, .. }
            | Self::DrinkMiasmaAntidote { mobile, .. }
            | Self::Eat { mobile, .. }
            | Self::GrowHungry { mobile }
            | Self::Hide { mobile, .. }
            | Self::Reveal { mobile }
            | Self::PoisonDamage { mobile, .. }
            | Self::KnockoutMobile { mobile, .. }
            | Self::EnlistExplorer { mobile }
            | Self::RecoverKnockoutCharge { mobile, .. }
            | Self::RepairGear { mobile, .. }
            | Self::Buy { buyer: mobile, .. }
            | Self::Gather { mobile, .. }
            | Self::Craft { mobile, .. }
            | Self::Sell { seller: mobile, .. }
            | Self::Trade {
                first: TradeSide { mobile, .. },
                ..
            }
            | Self::LiftItem { mobile, .. }
            | Self::DropItem { mobile, .. }
            | Self::ReturnHeldItem { mobile }
            | Self::EquipItem { mobile, .. } => Some(*mobile),
            Self::IssueDocument { issuer, .. } | Self::SealDocument { issuer, .. } => Some(*issuer),
            Self::ForgeDocument { forger, .. } => Some(*forger),
            Self::BreakSeal { actor, .. }
            | Self::DestroyDocument { actor, .. }
            | Self::PerformAction { actor, .. } => Some(*actor),
            Self::Strike { attacker, .. } => Some(*attacker),
            Self::CountMurder { murderer, .. } => Some(*murderer),
            Self::Tame { tamer, .. } => Some(*tamer),
            Self::OrderPet { master, .. } | Self::ReleasePet { master, .. } => Some(*master),
            Self::Mount { rider, .. } | Self::Dismount { rider } => Some(*rider),
            Self::Restore { actor, .. }
            | Self::Poison { actor, .. }
            | Self::CurePoison { actor, .. } => Some(*actor),
            Self::VerifyClaim { verifier, .. } => Some(*verifier),
            Self::ReviveDowned { rescuer, .. } => Some(*rescuer),
            Self::ExecuteDowned { attacker, .. } => Some(*attacker),
            Self::RecordFirstKill { explorer, .. }
            | Self::CountSpeciesKill { explorer, .. }
            | Self::AwardAchievement { explorer, .. }
            | Self::RestoreSoulPower { explorer, .. } => Some(*explorer),
        }
    }
}

/// Why the world refused a [`GameCommand`]. A refused command changes nothing, but is still
/// logged: a rejection is causality too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CommandRejection {
    /// Terrain blocks the step.
    Blocked,
    /// The world rejected the change (for example, the mobile is not in the world).
    Failed,
    /// A mind command's digest was stale or its target/preconditions no longer hold (RFC-0018 §5).
    StaleMindCommand,
}

impl CommandRejection {
    /// Every rejection, in declaration order.
    pub const ALL: [Self; 3] = [Self::Blocked, Self::Failed, Self::StaleMindCommand];

    /// Stable storage code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Failed => "failed",
            Self::StaleMindCommand => "stale_mind_command",
        }
    }

    /// Parses a code written by [`CommandRejection::as_str`].
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actor_is_the_mobile_that_acts() {
        let mobile = Serial::new(7);
        assert_eq!(
            GameCommand::EnterWorld {
                name: "Ann".to_string()
            }
            .actor(),
            None
        );
        assert_eq!(
            GameCommand::SpawnCreature {
                name: "a rabbit".to_string(),
                body: 0x00CD,
                hue: 0,
                facet: Facet::Felucca,
                at: Point3D::new(1, 2, 0),
                home: Point3D::new(1, 2, 0),
                range: 4,
                temper: Temper::Timid,
                stats: None,
            }
            .actor(),
            None
        );
        assert_eq!(GameCommand::LeaveWorld { mobile }.actor(), Some(mobile));
        assert_eq!(
            GameCommand::DeleteCharacter { mobile }.actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Move {
                mobile,
                direction: Direction::East,
                running: true
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::PerformAction {
                actor: mobile,
                action: PhysicalAction::Scrutinize {
                    target: Serial::new(9),
                },
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::SetWarMode {
                mobile,
                war_mode: true
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Attack {
                mobile,
                target: None
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Strike {
                attacker: mobile,
                defender: Serial::new(8),
                damage: 3
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(GameCommand::Resurrect { mobile }.actor(), Some(mobile));
        assert_eq!(
            GameCommand::Regenerate {
                mobile,
                hits: 1,
                stam: 1,
                mana: 0,
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(GameCommand::Tire { mobile, stam: 5 }.actor(), Some(mobile));
        assert_eq!(
            GameCommand::ConsumeItem {
                mobile,
                item: Serial::new(0x4000_0001),
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Restore {
                actor: mobile,
                patient: Serial::new(8),
                hits: 5,
                stam: 0,
                mana: 0,
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Eat {
                mobile,
                item: Serial::new(0x4000_0001),
                fill: 3,
                stam: 7,
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(GameCommand::GrowHungry { mobile }.actor(), Some(mobile));
        let biter = Serial::new(9);
        for (command, actor) in [
            (
                GameCommand::KnockoutMobile {
                    mobile,
                    attacker: Some(biter),
                    wake_tick: 900,
                },
                mobile,
            ),
            (
                GameCommand::ReviveDowned {
                    mobile,
                    rescuer: biter,
                },
                biter,
            ),
            (
                GameCommand::ExecuteDowned {
                    attacker: biter,
                    victim: mobile,
                },
                biter,
            ),
            (
                GameCommand::RecoverKnockoutCharge {
                    mobile,
                    cost_stones: 0,
                    paid: Vec::new(),
                },
                mobile,
            ),
            (
                GameCommand::RecordFirstKill {
                    explorer: mobile,
                    species_prefab: "Goblin".to_string(),
                    xp_awarded: 50,
                },
                mobile,
            ),
            (GameCommand::EnlistExplorer { mobile }, mobile),
            (
                GameCommand::DrinkMiasmaAntidote {
                    mobile,
                    item: Serial::new(0x4000_0001),
                    until_tick: 6_000,
                },
                mobile,
            ),
            (
                GameCommand::RestoreSoulPower {
                    explorer: mobile,
                    amount: 10,
                },
                mobile,
            ),
            (
                GameCommand::CountSpeciesKill {
                    explorer: mobile,
                    species_prefab: "Goblin".to_string(),
                },
                mobile,
            ),
            (
                GameCommand::AwardAchievement {
                    explorer: mobile,
                    achievement_id: 3,
                    xp_awarded: 100,
                },
                mobile,
            ),
            (
                GameCommand::EnterPortal {
                    mobile,
                    portal: biter,
                    dest_pos: Point3D::new(1, 1, 0),
                },
                mobile,
            ),
            (
                GameCommand::AbsorbEssence {
                    explorer: mobile,
                    essence: biter,
                },
                mobile,
            ),
            (
                GameCommand::AdvanceEssenceTaming {
                    explorer: mobile,
                    essence: biter,
                    delta: 5,
                },
                mobile,
            ),
            (
                GameCommand::RemoveEssence {
                    explorer: mobile,
                    essence: biter,
                    temple_fee: 40,
                    paid: Vec::new(),
                },
                mobile,
            ),
            (
                GameCommand::CastEssenceActive {
                    explorer: mobile,
                    essence: biter,
                    active_slot: 0,
                    target: Some(biter),
                    taming_delta: 50,
                },
                mobile,
            ),
            (
                GameCommand::InspectFragmentStone {
                    mobile,
                    stone: biter,
                    target_tick: 10,
                    radius: 6,
                },
                mobile,
            ),
        ] {
            assert_eq!(command.actor(), Some(actor), "{command:?}");
        }
        for command in [
            GameCommand::StartLabyrinthCycle {
                cycle_id: 1,
                plaza: Facet::Felucca,
                blue_at: Point3D::new(1, 1, 0),
                red_at: Point3D::new(2, 1, 0),
            },
            GameCommand::SetPortalState {
                portal: biter,
                open: true,
            },
            GameCommand::StandDescent {
                at: Point3D::new(1, 1, 0),
            },
            GameCommand::ExpelFloor {
                facet: Facet::Trammel,
                to_facet: Facet::Felucca,
                to_pos: Point3D::new(1, 1, 0),
            },
            GameCommand::DefineMagicStone {
                item_type: "MagicStone".to_string(),
                name: "magic stone".to_string(),
                graphic: 0x0F10,
                hue: 0,
                weight: 0,
                grade: 9,
            },
            GameCommand::FadeEssence { essence: biter },
        ] {
            assert_eq!(command.actor(), None, "the shard's clock: {command:?}");
        }
        assert_eq!(
            GameCommand::Poison {
                actor: biter,
                mobile,
                level: 1
            }
            .actor(),
            Some(biter)
        );
        assert_eq!(
            GameCommand::PoisonDamage {
                mobile,
                damage: 4,
                source: Some(biter)
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::CurePoison {
                actor: biter,
                mobile
            }
            .actor(),
            Some(biter)
        );
        assert_eq!(
            GameCommand::Hide {
                mobile,
                stealth_steps: 0
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(GameCommand::Reveal { mobile }.actor(), Some(mobile));
        assert_eq!(
            GameCommand::Tame {
                tamer: mobile,
                creature: Serial::new(8)
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::OrderPet {
                master: mobile,
                pet: Serial::new(8),
                order: PetOrder::Stay
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::ReleasePet {
                master: mobile,
                pet: Serial::new(8)
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Mount {
                rider: mobile,
                mount: Serial::new(8)
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::Dismount { rider: mobile }.actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::GainSkill {
                mobile,
                skill: 43,
                amount: 1,
                lower: false
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::GainStat {
                mobile,
                stat: Stat::Str,
                atrophy: false
            }
            .actor(),
            Some(mobile)
        );
        assert_eq!(
            GameCommand::DecayCorpse {
                item: Serial::new(0x4000_0001)
            }
            .actor(),
            None
        );
        assert_eq!(
            GameCommand::SpawnItemIn {
                item_type: "GoldCoin".to_string(),
                container: Serial::new(0x4000_0001),
                at: Point3D::new(40, 90, 0),
                amount: 12,
                hue: None,
            }
            .actor(),
            None
        );
    }

    #[test]
    fn rejection_codes_round_trip() {
        for rejection in CommandRejection::ALL {
            assert_eq!(CommandRejection::parse(rejection.as_str()), Some(rejection));
        }
        assert_eq!(CommandRejection::parse("ok"), None);
    }
}
