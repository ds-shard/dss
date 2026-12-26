//! Extended 2-layer skills wire protocol (`0xBF` subcommand `0x4E57`, "NW"; RFC-0046 Phase C).
//!
//! Strictly gated behind [`uo_types::Capabilities::SKILLS_EXT`] (bit 3). Clients without that
//! bit remain on legacy `0x3A` (`id < 58`) and never receive `0xBF 0x4E57`.
//!
//! All integers are big-endian. Strings are `len(u16 BE)` followed by valid UTF-8 bytes capped at
//! [`SKILLS_EXT_MAX_TEXT_BYTES`]. Every list count is validated against the `SKILLS_EXT_MAX_*`
//! constants in [`uo_types::packet_table`] before allocating.

use uo_types::SkillLock;
use uo_types::packet_table::{
    SKILLS_EXT_MAX_CHUNK_BYTES, SKILLS_EXT_MAX_DEFAULTS_PER_SKILL, SKILLS_EXT_MAX_DOMAINS,
    SKILLS_EXT_MAX_SKILLS_PER_CHUNK, SKILLS_EXT_MAX_STATE_ENTRIES, SKILLS_EXT_MAX_TEXT_BYTES,
    SKILLS_EXT_SUBCOMMAND,
};

use crate::codec::{PacketReader, PacketWriter, ProtocolError};

/// Fixed byte length of one encoded [`WireSkillState`] record.
pub const WIRE_SKILL_STATE_BYTES: usize = 11;

/// Fixed-point denominator for GURPS default factors (`100%`).
const FACTOR_BPS_MAX: u16 = 10_000;

/// Sentinel encoding `parent_id: None` on the wire.
const NO_PARENT_SENTINEL: u16 = u16::MAX;

/// Client -> Server opcodes under `0xBF 0x4E57`.
const C2S_REQUEST_CATALOG: u8 = 0x01;
const C2S_REQUEST_STATE: u8 = 0x02;
const C2S_SET_LOCK: u8 = 0x03;
const C2S_USE_SKILL: u8 = 0x04;

/// Server -> Client opcodes under `0xBF 0x4E57`.
const S2C_CATALOG_UP_TO_DATE: u8 = 0x00;
const S2C_CATALOG_CHUNK: u8 = 0x01;
const S2C_STATE_SNAPSHOT: u8 = 0x02;
const S2C_STATE_DELTA: u8 = 0x03;
const S2C_USABLE: u8 = 0x04;

/// Wire representation of a skill's hierarchy layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WireSkillLayer {
    /// Root skill attached directly to a systemic engine.
    Trunk = 0,
    /// Specialty or technique attached to a trunk parent.
    Specialty = 1,
}

impl WireSkillLayer {
    const fn to_wire(self) -> u8 {
        self as u8
    }

    const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Trunk),
            1 => Some(Self::Specialty),
            _ => None,
        }
    }
}

/// Wire representation of a skill's governing attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WireSkillAttr {
    /// Strength (`FOR`).
    For = 0,
    /// Dexterity (`DES`).
    Des = 1,
    /// Intelligence (`INT`).
    Int = 2,
    /// Willpower (`VON`).
    Von = 3,
}

impl WireSkillAttr {
    const fn to_wire(self) -> u8 {
        self as u8
    }

    const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::For),
            1 => Some(Self::Des),
            2 => Some(Self::Int),
            3 => Some(Self::Von),
            _ => None,
        }
    }
}

/// Wire representation of a skill's GURPS difficulty class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WireSkillDifficulty {
    /// Easy (`F`).
    Easy = 0,
    /// Average (`M`).
    Average = 1,
    /// Hard (`D`).
    Hard = 2,
    /// Very hard (`MD`).
    VeryHard = 3,
}

impl WireSkillDifficulty {
    const fn to_wire(self) -> u8 {
        self as u8
    }

    const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Easy),
            1 => Some(Self::Average),
            2 => Some(Self::Hard),
            3 => Some(Self::VeryHard),
            _ => None,
        }
    }
}

/// Wire representation of a skill's activation category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum WireSkillKind {
    /// Passive modifier or exposure resistance.
    Passive = 0,
    /// Active verb or triggered combat technique.
    Active = 1,
    /// Crafting or repair skill.
    Craft = 2,
    /// Ritual or spellcasting skill.
    Ritual = 3,
    /// Social, legal, or diplomatic skill.
    Social = 4,
}

impl WireSkillKind {
    const fn to_wire(self) -> u8 {
        self as u8
    }

    const fn from_wire(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Passive),
            1 => Some(Self::Active),
            2 => Some(Self::Craft),
            3 => Some(Self::Ritual),
            4 => Some(Self::Social),
            _ => None,
        }
    }
}

/// One GURPS default/synergy edge on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireSkillDefault {
    /// Target skill id whose direct base value feeds this default.
    pub skill_id: u16,
    /// Factor in basis points (`1..=10_000`).
    pub factor_bps: u16,
}

/// One domain descriptor carried in [`SkillsExtServer::CatalogChunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireSkillDomain {
    /// Unique ASCII `snake_case` slug.
    pub slug: String,
    /// UTF-8 display name.
    pub name: String,
    /// Unique engine identifier.
    pub engine: String,
}

/// One skill definition carried in [`SkillsExtServer::CatalogChunk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireSkillDef {
    /// Zero-based catalog skill id.
    pub id: u16,
    /// Index into the catalog's domain list.
    pub domain_index: u8,
    /// Hierarchy layer.
    pub layer: WireSkillLayer,
    /// Parent trunk id (`None` encoded as `0xFFFF`; `Some(0xFFFF)` is rejected).
    pub parent_id: Option<u16>,
    /// Governing attribute.
    pub base_attr: WireSkillAttr,
    /// Difficulty class.
    pub difficulty: WireSkillDifficulty,
    /// Activation kind.
    pub kind: WireSkillKind,
    /// Single-hop GURPS defaults.
    pub defaults: Vec<WireSkillDefault>,
    /// Unique ASCII `snake_case` slug.
    pub slug: String,
    /// UTF-8 display name.
    pub name: String,
    /// Short UTF-8 gameplay role description.
    pub role: String,
}

/// One live skill entry for progressive-discovery state snapshots and deltas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireSkillState {
    /// Zero-based catalog skill id.
    pub id: u16,
    /// Direct base value in tenths.
    pub base: u16,
    /// Effective value in tenths (direct base or best single-hop GURPS default).
    pub effective: u16,
    /// Highest base reached above the decay floor (`0` if untracked).
    pub peak_base: u16,
    /// Skill cap in tenths.
    pub cap: u16,
    /// Lock arrow direction.
    pub lock: SkillLock,
}

/// Client -> Server messages under `0xBF 0x4E57`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillsExtClient {
    /// Requests the catalog chunks unless the client already caches `known_hash` (`0` = uncached).
    RequestCatalog {
        /// Hash previously received from the server, or `0`.
        known_hash: u32,
    },
    /// Requests the player's sparse progressive-discovery state snapshot ("Minhas Skills").
    RequestState,
    /// Changes the lock arrow of any catalog skill id (`u16`).
    SetLock {
        /// Zero-based catalog skill id.
        skill: u16,
        /// New lock arrow.
        lock: SkillLock,
    },
    /// Activates a usable skill by catalog id (`u16`).
    UseSkill {
        /// Zero-based catalog skill id.
        skill: u16,
    },
}

/// Server -> Client messages under `0xBF 0x4E57`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillsExtServer {
    /// Confirms the client's cached catalog hash is current.
    CatalogUpToDate {
        /// Current deterministic catalog hash.
        catalog_hash: u32,
    },
    /// One chunk of the full catalog (`chunk_index < chunk_count`, `chunk_count >= 1`).
    CatalogChunk {
        /// Deterministic hash covering the entire catalog.
        catalog_hash: u32,
        /// Mastery decay floor in tenths (`700` = `70.0` provisional).
        decay_floor_tenths: u16,
        /// Zero-based index of this chunk.
        chunk_index: u16,
        /// Total number of chunks in this catalog transfer.
        chunk_count: u16,
        /// Domain descriptors (conventionally populated on chunk `0`).
        domains: Vec<WireSkillDomain>,
        /// Skill definitions carried in this chunk.
        skills: Vec<WireSkillDef>,
    },
    /// Full sparse state snapshot of the player's non-default skills ("Minhas Skills").
    StateSnapshot {
        /// Entries ordered by ascending skill id.
        entries: Vec<WireSkillState>,
    },
    /// Incremental state delta for one or more skills that changed.
    StateDelta {
        /// Changed entries ordered by ascending skill id.
        entries: Vec<WireSkillState>,
    },
    /// The skills [`SkillsExtClient::UseSkill`] does something for; the rest work by themselves
    /// or through what the player does.
    Usable {
        /// Zero-based catalog skill ids, ascending.
        skills: Vec<u16>,
    },
}

fn check_declared_len(declared_len: u16, r: &PacketReader<'_>) -> Result<(), ProtocolError> {
    let expected = 5 + r.remaining();
    if usize::from(declared_len) != expected {
        return Err(ProtocolError::InvalidDynamicLength {
            length: usize::from(declared_len),
        });
    }
    Ok(())
}

fn check_finished(r: &PacketReader<'_>) -> Result<(), ProtocolError> {
    if r.remaining() != 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext trailing bytes",
            value: u32::try_from(r.remaining()).unwrap_or(u32::MAX),
        });
    }
    Ok(())
}

fn check_bound(field: &'static str, len: usize, max: usize) -> Result<(), ProtocolError> {
    if len > max {
        return Err(ProtocolError::FieldOutOfRange {
            field,
            value: u32::try_from(len).unwrap_or(u32::MAX),
        });
    }
    Ok(())
}

fn write_text(w: &mut PacketWriter, field: &'static str, s: &str) -> Result<(), ProtocolError> {
    check_bound(field, s.len(), SKILLS_EXT_MAX_TEXT_BYTES)?;
    let len = u16::try_from(s.len()).map_err(|_| ProtocolError::FieldOutOfRange {
        field,
        value: u32::try_from(s.len()).unwrap_or(u32::MAX),
    })?;
    w.write_u16_be(len);
    w.write_bytes(s.as_bytes());
    Ok(())
}

fn read_text(r: &mut PacketReader<'_>, field: &'static str) -> Result<String, ProtocolError> {
    let len = usize::from(r.read_u16_be()?);
    check_bound(field, len, SKILLS_EXT_MAX_TEXT_BYTES)?;
    let bytes = r.read_bytes(len)?;
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|err| ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext utf8",
            value: u32::try_from(err.valid_up_to()).unwrap_or(u32::MAX),
        })
}

fn check_chunk_header(chunk_index: u16, chunk_count: u16) -> Result<(), ProtocolError> {
    if chunk_count == 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext chunk_count",
            value: 0,
        });
    }
    if chunk_index >= chunk_count {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext chunk_index",
            value: u32::from(chunk_index),
        });
    }
    Ok(())
}

fn check_factor_bps(factor_bps: u16) -> Result<(), ProtocolError> {
    if factor_bps == 0 || factor_bps > FACTOR_BPS_MAX {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext default factor_bps",
            value: u32::from(factor_bps),
        });
    }
    Ok(())
}

fn check_parent_id(parent_id: Option<u16>) -> Result<u16, ProtocolError> {
    match parent_id {
        None => Ok(NO_PARENT_SENTINEL),
        Some(NO_PARENT_SENTINEL) => Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext parent_id",
            value: u32::from(NO_PARENT_SENTINEL),
        }),
        Some(id) => Ok(id),
    }
}

/// Writes how many skills a list names.
fn write_state_count(w: &mut PacketWriter, count: usize) -> Result<(), ProtocolError> {
    let field = "0xBF skills_ext state count";
    check_bound(field, count, SKILLS_EXT_MAX_STATE_ENTRIES)?;
    let count = u16::try_from(count).map_err(|_| ProtocolError::FieldOutOfRange {
        field,
        value: u32::try_from(count).unwrap_or(u32::MAX),
    })?;
    w.write_u16_be(count);
    Ok(())
}

/// Reads how many skills a list names, `each` bytes long, once that many are there.
fn read_state_count(r: &mut PacketReader<'_>, each: usize) -> Result<usize, ProtocolError> {
    let count = usize::from(r.read_u16_be()?);
    check_bound(
        "0xBF skills_ext state count",
        count,
        SKILLS_EXT_MAX_STATE_ENTRIES,
    )?;
    check_remaining_for(r, count, each)?;
    Ok(count)
}

fn write_state_list(w: &mut PacketWriter, entries: &[WireSkillState]) -> Result<(), ProtocolError> {
    write_state_count(w, entries.len())?;
    for entry in entries {
        w.write_u16_be(entry.id);
        w.write_u16_be(entry.base);
        w.write_u16_be(entry.effective);
        w.write_u16_be(entry.peak_base);
        w.write_u16_be(entry.cap);
        w.write_u8(entry.lock.to_wire());
    }
    Ok(())
}

const MIN_DOMAIN_BYTES: usize = 6;
const MIN_SKILL_BYTES: usize = 16;
const MIN_DEFAULT_BYTES: usize = 4;

fn check_remaining_for(
    r: &PacketReader<'_>,
    count: usize,
    min_each: usize,
) -> Result<(), ProtocolError> {
    let needed = count.saturating_mul(min_each);
    if r.remaining() < needed {
        return Err(ProtocolError::UnexpectedEof {
            needed,
            remaining: r.remaining(),
        });
    }
    Ok(())
}

fn check_catalog_hash(catalog_hash: u32) -> Result<(), ProtocolError> {
    if catalog_hash == 0 {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext catalog_hash",
            value: 0,
        });
    }
    Ok(())
}

fn check_layer_parent(layer: WireSkillLayer, parent_id: Option<u16>) -> Result<(), ProtocolError> {
    match (layer, parent_id) {
        (WireSkillLayer::Trunk, None) | (WireSkillLayer::Specialty, Some(_)) => Ok(()),
        _ => Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext layer/parent",
            value: u32::from(layer.to_wire()),
        }),
    }
}

fn read_state_list(r: &mut PacketReader<'_>) -> Result<Vec<WireSkillState>, ProtocolError> {
    let count = read_state_count(r, WIRE_SKILL_STATE_BYTES)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let id = r.read_u16_be()?;
        let base = r.read_u16_be()?;
        let effective = r.read_u16_be()?;
        let peak_base = r.read_u16_be()?;
        let cap = r.read_u16_be()?;
        let raw_lock = r.read_u8()?;
        let lock = SkillLock::from_wire(raw_lock).ok_or(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext lock",
            value: u32::from(raw_lock),
        })?;
        entries.push(WireSkillState {
            id,
            base,
            effective,
            peak_base,
            cap,
            lock,
        });
    }
    Ok(entries)
}

/// Encodes a client-to-server `0xBF 0x4E57` message.
pub(crate) fn encode_skills_ext_client(req: &SkillsExtClient) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 12);
    w.write_u16_be(SKILLS_EXT_SUBCOMMAND);
    match req {
        SkillsExtClient::RequestCatalog { known_hash } => {
            w.write_u8(C2S_REQUEST_CATALOG);
            w.write_u32_be(*known_hash);
        }
        SkillsExtClient::RequestState => {
            w.write_u8(C2S_REQUEST_STATE);
        }
        SkillsExtClient::SetLock { skill, lock } => {
            w.write_u8(C2S_SET_LOCK);
            w.write_u16_be(*skill);
            w.write_u8(lock.to_wire());
        }
        SkillsExtClient::UseSkill { skill } => {
            w.write_u8(C2S_USE_SKILL);
            w.write_u16_be(*skill);
        }
    }
    w.finish()
}

/// Decodes a client-to-server `0xBF 0x4E57` payload (after the `0xBF`, length, and subcommand).
pub(crate) fn read_skills_ext_client(
    declared_len: u16,
    r: &mut PacketReader<'_>,
) -> Result<SkillsExtClient, ProtocolError> {
    check_declared_len(declared_len, r)?;
    let op = r.read_u8()?;
    let msg = match op {
        C2S_REQUEST_CATALOG => SkillsExtClient::RequestCatalog {
            known_hash: r.read_u32_be()?,
        },
        C2S_REQUEST_STATE => SkillsExtClient::RequestState,
        C2S_SET_LOCK => {
            let skill = r.read_u16_be()?;
            let raw_lock = r.read_u8()?;
            let lock = SkillLock::from_wire(raw_lock).ok_or(ProtocolError::FieldOutOfRange {
                field: "0xBF skills_ext lock",
                value: u32::from(raw_lock),
            })?;
            SkillsExtClient::SetLock { skill, lock }
        }
        C2S_USE_SKILL => SkillsExtClient::UseSkill {
            skill: r.read_u16_be()?,
        },
        other => {
            return Err(ProtocolError::FieldOutOfRange {
                field: "0xBF skills_ext client op",
                value: u32::from(other),
            });
        }
    };
    check_finished(r)?;
    Ok(msg)
}

/// Encodes a server-to-client `0xBF 0x4E57` message.
pub(crate) fn encode_skills_ext_server(msg: &SkillsExtServer) -> Result<Vec<u8>, ProtocolError> {
    let mut w = PacketWriter::dynamic(0xBF, 64);
    w.write_u16_be(SKILLS_EXT_SUBCOMMAND);
    match msg {
        SkillsExtServer::CatalogUpToDate { catalog_hash } => {
            check_catalog_hash(*catalog_hash)?;
            w.write_u8(S2C_CATALOG_UP_TO_DATE);
            w.write_u32_be(*catalog_hash);
        }
        SkillsExtServer::CatalogChunk {
            catalog_hash,
            decay_floor_tenths,
            chunk_index,
            chunk_count,
            domains,
            skills,
        } => {
            check_catalog_hash(*catalog_hash)?;
            check_chunk_header(*chunk_index, *chunk_count)?;
            check_bound(
                "0xBF skills_ext domain count",
                domains.len(),
                SKILLS_EXT_MAX_DOMAINS,
            )?;
            check_bound(
                "0xBF skills_ext skill count",
                skills.len(),
                SKILLS_EXT_MAX_SKILLS_PER_CHUNK,
            )?;
            w.write_u8(S2C_CATALOG_CHUNK);
            w.write_u32_be(*catalog_hash);
            w.write_u16_be(*decay_floor_tenths);
            w.write_u16_be(*chunk_index);
            w.write_u16_be(*chunk_count);
            let domain_count =
                u8::try_from(domains.len()).map_err(|_| ProtocolError::FieldOutOfRange {
                    field: "0xBF skills_ext domain count",
                    value: u32::try_from(domains.len()).unwrap_or(u32::MAX),
                })?;
            w.write_u8(domain_count);
            for domain in domains {
                write_text(&mut w, "0xBF skills_ext domain slug", &domain.slug)?;
                write_text(&mut w, "0xBF skills_ext domain name", &domain.name)?;
                write_text(&mut w, "0xBF skills_ext domain engine", &domain.engine)?;
            }
            let skill_count =
                u16::try_from(skills.len()).map_err(|_| ProtocolError::FieldOutOfRange {
                    field: "0xBF skills_ext skill count",
                    value: u32::try_from(skills.len()).unwrap_or(u32::MAX),
                })?;
            w.write_u16_be(skill_count);
            for skill in skills {
                check_bound(
                    "0xBF skills_ext defaults count",
                    skill.defaults.len(),
                    SKILLS_EXT_MAX_DEFAULTS_PER_SKILL,
                )?;
                let parent = check_parent_id(skill.parent_id)?;
                check_layer_parent(skill.layer, skill.parent_id)?;
                w.write_u16_be(skill.id);
                w.write_u8(skill.domain_index);
                w.write_u8(skill.layer.to_wire());
                w.write_u16_be(parent);
                w.write_u8(skill.base_attr.to_wire());
                w.write_u8(skill.difficulty.to_wire());
                w.write_u8(skill.kind.to_wire());
                let def_count = u8::try_from(skill.defaults.len()).map_err(|_| {
                    ProtocolError::FieldOutOfRange {
                        field: "0xBF skills_ext defaults count",
                        value: u32::try_from(skill.defaults.len()).unwrap_or(u32::MAX),
                    }
                })?;
                w.write_u8(def_count);
                for default in &skill.defaults {
                    check_factor_bps(default.factor_bps)?;
                    w.write_u16_be(default.skill_id);
                    w.write_u16_be(default.factor_bps);
                }
                write_text(&mut w, "0xBF skills_ext skill slug", &skill.slug)?;
                write_text(&mut w, "0xBF skills_ext skill name", &skill.name)?;
                write_text(&mut w, "0xBF skills_ext skill role", &skill.role)?;
            }
        }
        SkillsExtServer::StateSnapshot { entries } => {
            w.write_u8(S2C_STATE_SNAPSHOT);
            write_state_list(&mut w, entries)?;
        }
        SkillsExtServer::StateDelta { entries } => {
            w.write_u8(S2C_STATE_DELTA);
            write_state_list(&mut w, entries)?;
        }
        SkillsExtServer::Usable { skills } => {
            w.write_u8(S2C_USABLE);
            write_state_count(&mut w, skills.len())?;
            for &skill in skills {
                w.write_u16_be(skill);
            }
        }
    }
    let bytes = w.finish()?;
    if matches!(msg, SkillsExtServer::CatalogChunk { .. })
        && bytes.len() > SKILLS_EXT_MAX_CHUNK_BYTES
    {
        return Err(ProtocolError::FieldOutOfRange {
            field: "0xBF skills_ext chunk byte length",
            value: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
        });
    }
    Ok(bytes)
}

/// Decodes a server-to-client `0xBF 0x4E57` payload (after the `0xBF`, length, and subcommand).
pub(crate) fn read_skills_ext_server(
    declared_len: u16,
    r: &mut PacketReader<'_>,
) -> Result<SkillsExtServer, ProtocolError> {
    check_declared_len(declared_len, r)?;
    let op = r.read_u8()?;
    let msg = match op {
        S2C_CATALOG_UP_TO_DATE => {
            let catalog_hash = r.read_u32_be()?;
            check_catalog_hash(catalog_hash)?;
            SkillsExtServer::CatalogUpToDate { catalog_hash }
        }
        S2C_CATALOG_CHUNK => {
            if usize::from(declared_len) > SKILLS_EXT_MAX_CHUNK_BYTES {
                return Err(ProtocolError::FieldOutOfRange {
                    field: "0xBF skills_ext chunk byte length",
                    value: u32::from(declared_len),
                });
            }
            let catalog_hash = r.read_u32_be()?;
            check_catalog_hash(catalog_hash)?;
            let decay_floor_tenths = r.read_u16_be()?;
            let chunk_index = r.read_u16_be()?;
            let chunk_count = r.read_u16_be()?;
            check_chunk_header(chunk_index, chunk_count)?;

            let domain_count = usize::from(r.read_u8()?);
            check_bound(
                "0xBF skills_ext domain count",
                domain_count,
                SKILLS_EXT_MAX_DOMAINS,
            )?;
            check_remaining_for(r, domain_count, MIN_DOMAIN_BYTES)?;
            let mut domains = Vec::with_capacity(domain_count);
            for _ in 0..domain_count {
                let slug = read_text(r, "0xBF skills_ext domain slug")?;
                let name = read_text(r, "0xBF skills_ext domain name")?;
                let engine = read_text(r, "0xBF skills_ext domain engine")?;
                domains.push(WireSkillDomain { slug, name, engine });
            }

            let skill_count = usize::from(r.read_u16_be()?);
            check_bound(
                "0xBF skills_ext skill count",
                skill_count,
                SKILLS_EXT_MAX_SKILLS_PER_CHUNK,
            )?;
            check_remaining_for(r, skill_count, MIN_SKILL_BYTES)?;
            let mut skills = Vec::with_capacity(skill_count);
            for _ in 0..skill_count {
                let id = r.read_u16_be()?;
                let domain_index = r.read_u8()?;
                let raw_layer = r.read_u8()?;
                let layer =
                    WireSkillLayer::from_wire(raw_layer).ok_or(ProtocolError::FieldOutOfRange {
                        field: "0xBF skills_ext layer",
                        value: u32::from(raw_layer),
                    })?;
                let raw_parent = r.read_u16_be()?;
                let parent_id = (raw_parent != NO_PARENT_SENTINEL).then_some(raw_parent);
                check_layer_parent(layer, parent_id)?;
                let raw_attr = r.read_u8()?;
                let base_attr =
                    WireSkillAttr::from_wire(raw_attr).ok_or(ProtocolError::FieldOutOfRange {
                        field: "0xBF skills_ext base_attr",
                        value: u32::from(raw_attr),
                    })?;
                let raw_diff = r.read_u8()?;
                let difficulty = WireSkillDifficulty::from_wire(raw_diff).ok_or(
                    ProtocolError::FieldOutOfRange {
                        field: "0xBF skills_ext difficulty",
                        value: u32::from(raw_diff),
                    },
                )?;
                let raw_kind = r.read_u8()?;
                let kind =
                    WireSkillKind::from_wire(raw_kind).ok_or(ProtocolError::FieldOutOfRange {
                        field: "0xBF skills_ext kind",
                        value: u32::from(raw_kind),
                    })?;
                let def_count = usize::from(r.read_u8()?);
                check_bound(
                    "0xBF skills_ext defaults count",
                    def_count,
                    SKILLS_EXT_MAX_DEFAULTS_PER_SKILL,
                )?;
                check_remaining_for(r, def_count, MIN_DEFAULT_BYTES)?;
                let mut defaults = Vec::with_capacity(def_count);
                for _ in 0..def_count {
                    let skill_id = r.read_u16_be()?;
                    let factor_bps = r.read_u16_be()?;
                    check_factor_bps(factor_bps)?;
                    defaults.push(WireSkillDefault {
                        skill_id,
                        factor_bps,
                    });
                }
                let slug = read_text(r, "0xBF skills_ext skill slug")?;
                let name = read_text(r, "0xBF skills_ext skill name")?;
                let role = read_text(r, "0xBF skills_ext skill role")?;
                skills.push(WireSkillDef {
                    id,
                    domain_index,
                    layer,
                    parent_id,
                    base_attr,
                    difficulty,
                    kind,
                    defaults,
                    slug,
                    name,
                    role,
                });
            }

            SkillsExtServer::CatalogChunk {
                catalog_hash,
                decay_floor_tenths,
                chunk_index,
                chunk_count,
                domains,
                skills,
            }
        }
        S2C_STATE_SNAPSHOT => SkillsExtServer::StateSnapshot {
            entries: read_state_list(r)?,
        },
        S2C_STATE_DELTA => SkillsExtServer::StateDelta {
            entries: read_state_list(r)?,
        },
        S2C_USABLE => {
            let count = read_state_count(r, size_of::<u16>())?;
            let skills = (0..count)
                .map(|_| r.read_u16_be())
                .collect::<Result<_, _>>()?;
            SkillsExtServer::Usable { skills }
        }
        other => {
            return Err(ProtocolError::FieldOutOfRange {
                field: "0xBF skills_ext server op",
                value: u32::from(other),
            });
        }
    };
    check_finished(r)?;
    Ok(msg)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_types::{ClientVersion, SkillLock};

    use super::*;
    use crate::{
        ClientPacket, ServerPacket, decode_client_packet, decode_server_packet,
        encode_client_packet, encode_server_packet,
    };

    fn sample_chunk() -> SkillsExtServer {
        SkillsExtServer::CatalogChunk {
            catalog_hash: 0xDEAD_BEEF,
            decay_floor_tenths: 700,
            chunk_index: 0,
            chunk_count: 2,
            domains: vec![WireSkillDomain {
                slug: "combate_corpo_a_corpo".to_string(),
                name: "Combate Corpo a Corpo & Técnicas".to_string(),
                engine: "combat".to_string(),
            }],
            skills: vec![
                WireSkillDef {
                    id: 0,
                    domain_index: 0,
                    layer: WireSkillLayer::Trunk,
                    parent_id: None,
                    base_attr: WireSkillAttr::Des,
                    difficulty: WireSkillDifficulty::Average,
                    kind: WireSkillKind::Passive,
                    defaults: Vec::new(),
                    slug: "espadas_1m".to_string(),
                    name: "Espadas 1M".to_string(),
                    role: "Corte, precisão e cadência".to_string(),
                },
                WireSkillDef {
                    id: 250,
                    domain_index: 0,
                    layer: WireSkillLayer::Specialty,
                    parent_id: Some(0),
                    base_attr: WireSkillAttr::Int,
                    difficulty: WireSkillDifficulty::VeryHard,
                    kind: WireSkillKind::Craft,
                    defaults: vec![
                        WireSkillDefault {
                            skill_id: 0,
                            factor_bps: 5_000,
                        },
                        WireSkillDefault {
                            skill_id: 1,
                            factor_bps: 4_000,
                        },
                    ],
                    slug: "explosivos_detonadores".to_string(),
                    name: "Explosivos & Detonadores".to_string(),
                    role: "Cargas reativas sobre Química Material B1".to_string(),
                },
            ],
        }
    }

    #[test]
    fn client_variants_round_trip_and_reject_truncation() {
        let cases = [
            SkillsExtClient::RequestCatalog { known_hash: 0 },
            SkillsExtClient::RequestCatalog {
                known_hash: 0x1234_5678,
            },
            SkillsExtClient::RequestState,
            SkillsExtClient::SetLock {
                skill: 250,
                lock: SkillLock::Locked,
            },
            SkillsExtClient::UseSkill { skill: 261 },
        ];
        for req in cases {
            let pkt = ClientPacket::SkillsExt(req.clone());
            let wire = encode_client_packet(&pkt).expect("encode client skills_ext");
            assert_eq!(decode_client_packet(&wire).expect("decode"), pkt);
            for cut in 1..wire.len() {
                assert!(
                    decode_client_packet(&wire[..cut]).is_err(),
                    "cut at {cut} for {req:?}"
                );
            }
            let mut trailing = wire.clone();
            trailing.push(0xAA);
            let new_len = u16::try_from(trailing.len()).expect("fits u16");
            trailing[1..3].copy_from_slice(&new_len.to_be_bytes());
            assert!(
                decode_client_packet(&trailing).is_err(),
                "trailing byte must fail for {req:?}"
            );
            let mut mismatched = wire.clone();
            let bad_len = u16::try_from(mismatched.len() + 1).expect("fits u16");
            mismatched[1..3].copy_from_slice(&bad_len.to_be_bytes());
            assert!(decode_client_packet(&mismatched).is_err());
        }
    }

    #[test]
    fn pins_raw_wire_vectors() {
        let vectors_c: &[(SkillsExtClient, &[u8])] = &[
            (
                SkillsExtClient::RequestCatalog {
                    known_hash: 0x1234_5678,
                },
                &[0xBF, 0x00, 0x0A, 0x4E, 0x57, 0x01, 0x12, 0x34, 0x56, 0x78],
            ),
            (
                SkillsExtClient::RequestState,
                &[0xBF, 0x00, 0x06, 0x4E, 0x57, 0x02],
            ),
            (
                SkillsExtClient::SetLock {
                    skill: 250,
                    lock: SkillLock::Locked,
                },
                &[0xBF, 0x00, 0x09, 0x4E, 0x57, 0x03, 0x00, 0xFA, 0x02],
            ),
            (
                SkillsExtClient::UseSkill { skill: 261 },
                &[0xBF, 0x00, 0x08, 0x4E, 0x57, 0x04, 0x01, 0x05],
            ),
        ];
        for (req, expected) in vectors_c {
            let wire = encode_client_packet(&ClientPacket::SkillsExt(req.clone())).expect("encode");
            assert_eq!(wire.as_slice(), *expected);
            assert_eq!(
                decode_client_packet(expected).expect("decode"),
                ClientPacket::SkillsExt(req.clone())
            );
        }

        let vectors_s: &[(SkillsExtServer, &[u8])] = &[
            (
                SkillsExtServer::CatalogUpToDate {
                    catalog_hash: 0xCAFE_BABE,
                },
                &[0xBF, 0x00, 0x0A, 0x4E, 0x57, 0x00, 0xCA, 0xFE, 0xBA, 0xBE],
            ),
            (
                SkillsExtServer::StateSnapshot {
                    entries: Vec::new(),
                },
                &[0xBF, 0x00, 0x08, 0x4E, 0x57, 0x02, 0x00, 0x00],
            ),
            (
                SkillsExtServer::StateDelta {
                    entries: vec![WireSkillState {
                        id: 250,
                        base: 850,
                        effective: 850,
                        peak_base: 850,
                        cap: 1000,
                        lock: SkillLock::Locked,
                    }],
                },
                &[
                    0xBF, 0x00, 0x13, 0x4E, 0x57, 0x03, 0x00, 0x01, 0x00, 0xFA, 0x03, 0x52, 0x03,
                    0x52, 0x03, 0x52, 0x03, 0xE8, 0x02,
                ],
            ),
            (
                SkillsExtServer::Usable {
                    skills: vec![62, 261],
                },
                &[
                    0xBF, 0x00, 0x0C, 0x4E, 0x57, 0x04, 0x00, 0x02, 0x00, 0x3E, 0x01, 0x05,
                ],
            ),
        ];
        for (msg, expected) in vectors_s {
            let wire = encode_server_packet(&ServerPacket::SkillsExt(msg.clone())).expect("encode");
            assert_eq!(wire.as_slice(), *expected);
            assert_eq!(
                decode_server_packet(expected, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
                ServerPacket::SkillsExt(msg.clone())
            );
        }
    }

    #[test]
    fn server_variants_round_trip_and_reject_truncation() {
        let state = vec![
            WireSkillState {
                id: 0,
                base: 800,
                effective: 800,
                peak_base: 850,
                cap: 1000,
                lock: SkillLock::Up,
            },
            WireSkillState {
                id: 261,
                base: 0,
                effective: 400,
                peak_base: 0,
                cap: 1000,
                lock: SkillLock::Down,
            },
        ];
        let cases = [
            SkillsExtServer::CatalogUpToDate {
                catalog_hash: 0xCAFE_BABE,
            },
            sample_chunk(),
            SkillsExtServer::StateSnapshot {
                entries: Vec::new(),
            },
            SkillsExtServer::StateSnapshot {
                entries: state.clone(),
            },
            SkillsExtServer::StateDelta { entries: state },
            SkillsExtServer::Usable { skills: Vec::new() },
            SkillsExtServer::Usable {
                skills: vec![62, 202],
            },
        ];
        for msg in cases {
            let pkt = ServerPacket::SkillsExt(msg.clone());
            let wire = encode_server_packet(&pkt).expect("encode server skills_ext");
            assert_eq!(
                decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode"),
                pkt
            );
            for cut in 1..wire.len() {
                assert!(
                    decode_server_packet(&wire[..cut], ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                    "cut at {cut} for {msg:?}"
                );
            }
            let mut bad_len = wire.clone();
            let longer = u16::try_from(bad_len.len() + 1).expect("fits u16");
            bad_len[1..3].copy_from_slice(&longer.to_be_bytes());
            assert!(
                decode_server_packet(&bad_len, ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "declared length mismatch must fail"
            );
            let mut trailing = wire.clone();
            trailing.push(0xAA);
            let with_extra = u16::try_from(trailing.len()).expect("fits u16");
            trailing[1..3].copy_from_slice(&with_extra.to_be_bytes());
            assert!(
                decode_server_packet(&trailing, ClientVersion::DEFAULT_CLASSIC_UO).is_err(),
                "trailing byte must fail"
            );
        }
    }

    #[test]
    fn rejects_invalid_ops_enums_utf8_and_bounds() {
        let decode_s = |raw: &[u8]| decode_server_packet(raw, ClientVersion::DEFAULT_CLASSIC_UO);

        // Unknown opcodes.
        assert!(decode_client_packet(&[0xBF, 0x00, 0x06, 0x4E, 0x57, 0x7F]).is_err());
        assert!(decode_s(&[0xBF, 0x00, 0x06, 0x4E, 0x57, 0x7F]).is_err());

        // Invalid lock on C->S SetLock.
        assert!(
            decode_client_packet(&[0xBF, 0x00, 0x09, 0x4E, 0x57, 0x03, 0x00, 0x01, 0x03]).is_err()
        );

        // Invalid chunk header (count=0, index>=count).
        let mut zero_count = sample_chunk();
        if let SkillsExtServer::CatalogChunk { chunk_count, .. } = &mut zero_count {
            *chunk_count = 0;
        }
        assert!(encode_server_packet(&ServerPacket::SkillsExt(zero_count)).is_err());
        assert!(
            decode_s(&[
                0xBF, 0x00, 0x13, 0x4E, 0x57, 0x01, 0x00, 0x00, 0x00, 0x01, 0x02, 0xBC, 0x00, 0x01,
                0x00, 0x01, 0x00, 0x00, 0x00,
            ])
            .is_err()
        );

        // Invalid factor_bps (0 and 10_001) and reserved parent_id (u16::MAX).
        for bad_factor in [0, 10_001] {
            let mut chunk = sample_chunk();
            if let SkillsExtServer::CatalogChunk { skills, .. } = &mut chunk {
                skills[1].defaults[0].factor_bps = bad_factor;
            }
            assert!(encode_server_packet(&ServerPacket::SkillsExt(chunk)).is_err());
        }
        let mut bad_parent = sample_chunk();
        if let SkillsExtServer::CatalogChunk { skills, .. } = &mut bad_parent {
            skills[1].parent_id = Some(u16::MAX);
        }
        assert!(encode_server_packet(&ServerPacket::SkillsExt(bad_parent)).is_err());

        // Usable: more ids than the bound, and more than there are.
        assert!(decode_s(&[0xBF, 0x00, 0x08, 0x4E, 0x57, 0x04, 0x04, 0x01]).is_err());
        assert!(decode_s(&[0xBF, 0x00, 0x0A, 0x4E, 0x57, 0x04, 0x00, 0x02, 0x00, 0x3E]).is_err());
        let too_many = SkillsExtServer::Usable {
            skills: vec![0; SKILLS_EXT_MAX_STATE_ENTRIES + 1],
        };
        assert!(encode_server_packet(&ServerPacket::SkillsExt(too_many)).is_err());

        // Invalid UTF-8 in domain slug.
        assert!(
            decode_s(&[
                0xBF, 0x00, 0x17, 0x4E, 0x57, 0x01, 0x00, 0x00, 0x00, 0x01, 0x02, 0xBC, 0x00, 0x00,
                0x00, 0x01, 0x01, 0x00, 0x02, 0xFF, 0xFE, 0x00, 0x00,
            ])
            .is_err()
        );

        // Invalid enum discriminants (layer, attr, difficulty, kind).
        let base_wire = encode_server_packet(&ServerPacket::SkillsExt(sample_chunk()))
            .expect("encode sample chunk");
        // Find skill 0 offset: after op(1)+hash(4)+floor(2)+idx(2)+cnt(2)+dom_cnt(1)+domains+skill_cnt(2).
        let d = match sample_chunk() {
            SkillsExtServer::CatalogChunk { domains, .. } => domains,
            _ => unreachable!(),
        };
        let domain_bytes: usize = d
            .iter()
            .map(|dom| 6 + dom.slug.len() + dom.name.len() + dom.engine.len())
            .sum();
        let skill0_off = 5 + 1 + 4 + 2 + 2 + 2 + 1 + domain_bytes + 2;
        for (rel, bad) in [(3, 2u8), (6, 4), (7, 4), (8, 5)] {
            let mut mutated = base_wire.clone();
            mutated[skill0_off + rel] = bad;
            assert!(
                decode_s(&mutated).is_err(),
                "invalid enum at rel {rel} should fail"
            );
        }

        // Oversized state count rejected before allocation.
        let over_count = (SKILLS_EXT_MAX_STATE_ENTRIES + 1) as u16;
        let [hi, lo] = over_count.to_be_bytes();
        assert!(decode_s(&[0xBF, 0x00, 0x08, 0x4E, 0x57, 0x02, hi, lo]).is_err());

        // Oversized text rejected on encode.
        let long = "a".repeat(SKILLS_EXT_MAX_TEXT_BYTES + 1);
        let mut big = sample_chunk();
        if let SkillsExtServer::CatalogChunk { domains, .. } = &mut big {
            domains[0].name = long;
        }
        assert!(encode_server_packet(&ServerPacket::SkillsExt(big)).is_err());

        // Zero catalog hash rejected on both encode and decode.
        assert!(
            encode_server_packet(&ServerPacket::SkillsExt(SkillsExtServer::CatalogUpToDate {
                catalog_hash: 0
            }))
            .is_err()
        );
        assert!(decode_s(&[0xBF, 0x00, 0x0A, 0x4E, 0x57, 0x00, 0x00, 0x00, 0x00, 0x00]).is_err());

        // Truncated StateSnapshot with matched declared length fails pre-alloc check.
        assert!(decode_s(&[0xBF, 0x00, 0x08, 0x4E, 0x57, 0x02, 0x00, 0x02]).is_err());

        // Invalid lock byte on S->C StateDelta.
        assert!(
            decode_s(&[
                0xBF, 0x00, 0x13, 0x4E, 0x57, 0x03, 0x00, 0x01, 0x00, 0xFA, 0x03, 0x52, 0x03, 0x52,
                0x03, 0x52, 0x03, 0xE8, 0x03,
            ])
            .is_err()
        );

        // Oversized domain_count (> 64) and skill_count (> 512) rejected on decode.
        assert!(
            decode_s(&[
                0xBF, 0x00, 0x11, 0x4E, 0x57, 0x01, 0x00, 0x00, 0x00, 0x01, 0x02, 0xBC, 0x00, 0x00,
                0x00, 0x01, 0x41,
            ])
            .is_err()
        );
        assert!(
            decode_s(&[
                0xBF, 0x00, 0x13, 0x4E, 0x57, 0x01, 0x00, 0x00, 0x00, 0x01, 0x02, 0xBC, 0x00, 0x00,
                0x00, 0x01, 0x00, 0x02, 0x01,
            ])
            .is_err()
        );
        // Crafted short CatalogChunk with skill_count = 512 fails remaining check before alloc.
        assert!(
            decode_s(&[
                0xBF, 0x00, 0x13, 0x4E, 0x57, 0x01, 0x00, 0x00, 0x00, 0x01, 0x02, 0xBC, 0x00, 0x00,
                0x00, 0x01, 0x00, 0x02, 0x00,
            ])
            .is_err()
        );
        // Layer/parent mismatch rejected on encode (Trunk with parent, Specialty without parent).
        let mut trunk_with_parent = sample_chunk();
        if let SkillsExtServer::CatalogChunk { skills, .. } = &mut trunk_with_parent {
            skills[0].parent_id = Some(1);
        }
        assert!(encode_server_packet(&ServerPacket::SkillsExt(trunk_with_parent)).is_err());
        let mut spec_without_parent = sample_chunk();
        if let SkillsExtServer::CatalogChunk { skills, .. } = &mut spec_without_parent {
            skills[1].parent_id = None;
        }
        assert!(encode_server_packet(&ServerPacket::SkillsExt(spec_without_parent)).is_err());
    }
}
