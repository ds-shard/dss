//! Server-side `0xBF 0x4E57` (`skills_ext`) streaming and progressive-discovery state
//! (RFC-0046 Phase C).
//!
//! Strictly gated behind [`Capabilities::SKILLS_EXT`] (bit 3). Clients without that bit stay on
//! legacy `0x3A` (`id < 58`). The embedded 2-layer catalog is packed into deterministic chunks
//! (`<= SKILLS_EXT_MAX_CHUNK_BYTES`) once per process and fingerprinted with a 32-bit FNV-1a
//! hash (`0` reserved for "uncached").

use std::collections::BTreeSet;
use std::sync::OnceLock;

use tracing::{debug, warn};
use uo_ecsr::{GameCommand, Skills};
use uo_net::SessionId;
use uo_protocol::{
    ServerPacket, SkillsExtClient, SkillsExtServer, WireSkillAttr, WireSkillDef, WireSkillDefault,
    WireSkillDifficulty, WireSkillDomain, WireSkillKind, WireSkillLayer, WireSkillState,
    encode_server_packet,
};
use uo_types::packet_table::SKILLS_EXT_MAX_CHUNK_BYTES;
use uo_types::{Capabilities, SKILL_CAP, Serial};

use crate::hiding::USABLE;
use crate::skills_catalog::{
    SkillAttr, SkillCatalog, SkillDef, SkillDifficulty, SkillKind, SkillLayer, TRUNK_DEFAULT_BPS,
};
use crate::state::ShardState;

/// Cached wire chunks and deterministic hash of the embedded catalog.
#[derive(Debug)]
struct CachedWireCatalog {
    catalog_hash: u32,
    chunks: Vec<SkillsExtServer>,
}

const FNV_OFFSET_BASIS: u32 = 0x811C_9DC5;
const FNV_PRIME: u32 = 0x0100_0193;

fn fnv1a_update(mut hash: u32, bytes: &[u8]) -> u32 {
    for &byte in bytes {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn wire_layer(layer: SkillLayer) -> WireSkillLayer {
    match layer {
        SkillLayer::Trunk => WireSkillLayer::Trunk,
        SkillLayer::Specialty => WireSkillLayer::Specialty,
    }
}

fn wire_attr(attr: SkillAttr) -> WireSkillAttr {
    match attr {
        SkillAttr::For => WireSkillAttr::For,
        SkillAttr::Des => WireSkillAttr::Des,
        SkillAttr::Int => WireSkillAttr::Int,
        SkillAttr::Von => WireSkillAttr::Von,
    }
}

fn wire_difficulty(diff: SkillDifficulty) -> WireSkillDifficulty {
    match diff {
        SkillDifficulty::Easy => WireSkillDifficulty::Easy,
        SkillDifficulty::Average => WireSkillDifficulty::Average,
        SkillDifficulty::Hard => WireSkillDifficulty::Hard,
        SkillDifficulty::VeryHard => WireSkillDifficulty::VeryHard,
    }
}

fn wire_kind(kind: SkillKind) -> WireSkillKind {
    match kind {
        SkillKind::Passive => WireSkillKind::Passive,
        SkillKind::Active => WireSkillKind::Active,
        SkillKind::Craft => WireSkillKind::Craft,
        SkillKind::Ritual => WireSkillKind::Ritual,
        SkillKind::Social => WireSkillKind::Social,
    }
}

/// Encoded byte length of a chunk header/payload for greedy chunk partitioning.
fn encoded_chunk_len(
    decay_floor_tenths: u16,
    domains: &[WireSkillDomain],
    skills: &[WireSkillDef],
) -> Result<usize, String> {
    let chunk = SkillsExtServer::CatalogChunk {
        catalog_hash: 1,
        decay_floor_tenths,
        chunk_index: 0,
        chunk_count: 1,
        domains: domains.to_vec(),
        skills: skills.to_vec(),
    };
    encode_server_packet(&ServerPacket::SkillsExt(chunk))
        .map(|bytes| bytes.len())
        .map_err(|err| err.to_string())
}

fn build_wire_catalog(catalog: &SkillCatalog) -> Result<CachedWireCatalog, String> {
    let domains: Vec<WireSkillDomain> = catalog
        .domains()
        .iter()
        .map(|d| WireSkillDomain {
            slug: d.slug.clone(),
            name: d.name.clone(),
            engine: d.engine.clone(),
        })
        .collect();
    let all_skills: Vec<WireSkillDef> = catalog
        .skills()
        .iter()
        .map(|s| {
            let domain_index = u8::try_from(s.domain_index)
                .map_err(|_| format!("domain_index {} exceeds u8::MAX", s.domain_index))?;
            Ok(WireSkillDef {
                id: s.id,
                domain_index,
                layer: wire_layer(s.layer),
                parent_id: s.parent_id,
                base_attr: wire_attr(s.base_attr),
                difficulty: wire_difficulty(s.difficulty),
                kind: wire_kind(s.kind),
                defaults: wire_defaults(s),
                slug: s.slug.clone(),
                name: s.name.clone(),
                role: s.role.clone(),
            })
        })
        .collect::<Result<_, String>>()?;

    let floor = catalog.decay_floor_tenths();
    let mut raw_chunks: Vec<(Vec<WireSkillDomain>, Vec<WireSkillDef>)> = Vec::new();
    let mut current_domains = domains;
    let mut current_skills: Vec<WireSkillDef> = Vec::new();

    for skill in all_skills {
        current_skills.push(skill);
        if encoded_chunk_len(floor, &current_domains, &current_skills).is_err() {
            let Some(overflow) = current_skills.pop() else {
                return Err("single skill cannot fit in a skills_ext chunk".to_string());
            };
            if current_skills.is_empty() && current_domains.is_empty() {
                return Err(format!(
                    "skill {} exceeds SKILLS_EXT_MAX_CHUNK_BYTES ({SKILLS_EXT_MAX_CHUNK_BYTES})",
                    overflow.id
                ));
            }
            raw_chunks.push((std::mem::take(&mut current_domains), current_skills));
            current_skills = vec![overflow];
        }
    }
    if !current_domains.is_empty() || !current_skills.is_empty() || raw_chunks.is_empty() {
        raw_chunks.push((current_domains, current_skills));
    }

    let chunk_count = u16::try_from(raw_chunks.len())
        .map_err(|_| "skills_ext chunk count exceeds u16::MAX".to_string())?;
    let mut hash = FNV_OFFSET_BASIS;
    let mut chunks = Vec::with_capacity(raw_chunks.len());

    for (idx, (domains, skills)) in raw_chunks.into_iter().enumerate() {
        let chunk_index = u16::try_from(idx)
            .map_err(|_| "skills_ext chunk index exceeds u16::MAX".to_string())?;
        let placeholder = SkillsExtServer::CatalogChunk {
            catalog_hash: 1,
            decay_floor_tenths: floor,
            chunk_index,
            chunk_count,
            domains,
            skills,
        };
        let bytes = encode_server_packet(&ServerPacket::SkillsExt(placeholder.clone()))
            .map_err(|err| err.to_string())?;
        if bytes.len() > SKILLS_EXT_MAX_CHUNK_BYTES {
            return Err(format!(
                "skills_ext chunk {chunk_index} is {} bytes (limit {SKILLS_EXT_MAX_CHUNK_BYTES})",
                bytes.len()
            ));
        }
        hash = fnv1a_update(hash, &bytes);
        chunks.push(placeholder);
    }

    // Reserve 0 exclusively for "uncached" on the client.
    let catalog_hash = if hash == 0 { 1 } else { hash };
    for chunk in &mut chunks {
        if let SkillsExtServer::CatalogChunk {
            catalog_hash: slot, ..
        } = chunk
        {
            *slot = catalog_hash;
        }
    }

    Ok(CachedWireCatalog {
        catalog_hash,
        chunks,
    })
}

/// The defaults of `skill` as the client gets them: the catalog's own, and, for a specialty
/// whose own do not name its trunk, the trunk at [`TRUNK_DEFAULT_BPS`], as
/// [`SkillCatalog::effective_skill`] counts it (RFC-0046 Phase B3).
fn wire_defaults(skill: &SkillDef) -> Vec<WireSkillDefault> {
    let mut defaults: Vec<WireSkillDefault> = skill
        .defaults
        .iter()
        .map(|d| WireSkillDefault {
            skill_id: d.skill_id,
            factor_bps: d.factor_bps,
        })
        .collect();
    if let Some(trunk) = skill.parent_id
        && !skill.defaults.iter().any(|d| d.skill_id == trunk)
    {
        defaults.push(WireSkillDefault {
            skill_id: trunk,
            factor_bps: TRUNK_DEFAULT_BPS,
        });
    }
    defaults
}

fn cached_wire_catalog() -> &'static CachedWireCatalog {
    static CACHE: OnceLock<CachedWireCatalog> = OnceLock::new();
    CACHE.get_or_init(|| match build_wire_catalog(SkillCatalog::embedded()) {
        Ok(cache) => cache,
        Err(err) => panic!("embedded skills_ext wire catalog build failed: {err}"),
    })
}

/// Builds one [`WireSkillState`] record including single-hop effective skill value.
pub(crate) fn build_skill_state_entry(
    catalog: &SkillCatalog,
    skills: &Skills,
    id: u16,
) -> WireSkillState {
    let value = skills.get(id);
    let effective = catalog.effective_skill(id, |src| skills.get(src).base);
    WireSkillState {
        id,
        base: value.base,
        effective,
        peak_base: value.peak_base,
        cap: SKILL_CAP,
        lock: value.lock,
    }
}

/// Builds the sparse progressive-discovery snapshot ("Minhas Skills") for `skills`.
pub(crate) fn build_state_snapshot(catalog: &SkillCatalog, skills: &Skills) -> SkillsExtServer {
    let entries = skills
        .0
        .keys()
        .map(|&id| build_skill_state_entry(catalog, skills, id))
        .collect();
    SkillsExtServer::StateSnapshot { entries }
}

/// Builds an incremental delta covering every key whose base, effective, peak, or lock changed.
pub(crate) fn build_state_delta(
    catalog: &SkillCatalog,
    before: &Skills,
    after: &Skills,
) -> Option<SkillsExtServer> {
    let keys: BTreeSet<u16> = before.0.keys().chain(after.0.keys()).copied().collect();
    let entries: Vec<WireSkillState> = keys
        .into_iter()
        .filter_map(|id| {
            let now = build_skill_state_entry(catalog, after, id);
            let was = build_skill_state_entry(catalog, before, id);
            (was != now).then_some(now)
        })
        .collect();
    (!entries.is_empty()).then_some(SkillsExtServer::StateDelta { entries })
}

impl ShardState {
    /// Whether `session` negotiated [`Capabilities::SKILLS_EXT`].
    pub(crate) fn session_has_skills_ext(&self, session: SessionId) -> bool {
        self.sessions
            .get(&session)
            .is_some_and(|state| state.capabilities.contains(Capabilities::SKILLS_EXT))
    }

    /// Sends the sparse progressive-discovery snapshot ("Minhas Skills") for `mobile`.
    pub(crate) async fn send_skills_ext_snapshot(&self, session: SessionId, mobile: Serial) {
        let Ok(skills) = self.world.skills_of(mobile) else {
            return;
        };
        let msg = build_state_snapshot(SkillCatalog::embedded(), &skills);
        self.send_packet(session, ServerPacket::SkillsExt(msg))
            .await;
    }

    /// Sends an incremental `StateDelta` when any entry or derived effective value moved.
    pub(crate) async fn send_skills_ext_delta(
        &self,
        session: SessionId,
        before: &Skills,
        after: &Skills,
    ) {
        if let Some(msg) = build_state_delta(SkillCatalog::embedded(), before, after) {
            self.send_packet(session, ServerPacket::SkillsExt(msg))
                .await;
        }
    }

    /// Sends a single-entry confirmation delta for `skill` (used for lock changes).
    pub(crate) async fn send_skills_ext_entry(&self, session: SessionId, mobile: Serial, id: u16) {
        let Ok(skills) = self.world.skills_of(mobile) else {
            return;
        };
        let entry = build_skill_state_entry(SkillCatalog::embedded(), &skills, id);
        self.send_packet(
            session,
            ServerPacket::SkillsExt(SkillsExtServer::StateDelta {
                entries: vec![entry],
            }),
        )
        .await;
    }

    /// Handles incoming `0xBF 0x4E57` requests from clients that negotiated
    /// [`Capabilities::SKILLS_EXT`]. Requests from vanilla clients are ignored.
    pub(crate) async fn handle_skills_ext(&mut self, session: SessionId, req: SkillsExtClient) {
        if !self.session_has_skills_ext(session) {
            debug!(
                ?session,
                ?req,
                "0xBF 0x4E57 ignored without SKILLS_EXT capability"
            );
            return;
        }
        match req {
            SkillsExtClient::RequestCatalog { known_hash } => {
                let cached = cached_wire_catalog();
                if known_hash != 0 && known_hash == cached.catalog_hash {
                    self.send_packet(
                        session,
                        ServerPacket::SkillsExt(SkillsExtServer::CatalogUpToDate {
                            catalog_hash: cached.catalog_hash,
                        }),
                    )
                    .await;
                } else {
                    for chunk in &cached.chunks {
                        self.send_packet(session, ServerPacket::SkillsExt(chunk.clone()))
                            .await;
                    }
                }
                let usable = SkillsExtServer::Usable {
                    skills: USABLE.to_vec(),
                };
                self.send_packet(session, ServerPacket::SkillsExt(usable))
                    .await;
            }
            SkillsExtClient::RequestState => {
                let Some(&mobile) = self.session_to_serial.get(&session) else {
                    return;
                };
                self.send_skills_ext_snapshot(session, mobile).await;
            }
            SkillsExtClient::SetLock { skill, lock } => {
                let Some(&mobile) = self.session_to_serial.get(&session) else {
                    return;
                };
                if SkillCatalog::embedded().get(skill).is_none() {
                    warn!(
                        ?session,
                        skill, "0xBF 0x4E57 lock change for unknown skill ignored"
                    );
                    return;
                }
                if self
                    .apply_command(GameCommand::SetSkillLock {
                        mobile,
                        skill,
                        lock,
                    })
                    .is_err()
                {
                    return;
                }
                self.send_skills_ext_entry(session, mobile, skill).await;
            }
            SkillsExtClient::UseSkill { skill } => {
                self.use_skill_of(session, Some(skill)).await;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use uo_protocol::decode_server_packet;
    use uo_types::ClientVersion;

    use super::*;

    #[test]
    fn embedded_wire_catalog_chunks_fit_budget_and_round_trip() {
        let cached = cached_wire_catalog();
        assert_ne!(cached.catalog_hash, 0);
        assert!(!cached.chunks.is_empty());

        let expected_count = SkillCatalog::embedded().skills().len();
        let expected_domains = SkillCatalog::embedded().domains().len();
        let mut seen_domains = Vec::new();
        let mut seen_skills = Vec::new();

        for (idx, chunk) in cached.chunks.iter().enumerate() {
            let wire =
                encode_server_packet(&ServerPacket::SkillsExt(chunk.clone())).expect("encode");
            assert!(
                wire.len() <= SKILLS_EXT_MAX_CHUNK_BYTES,
                "chunk {idx} is {} bytes (limit {SKILLS_EXT_MAX_CHUNK_BYTES})",
                wire.len()
            );
            let decoded =
                decode_server_packet(&wire, ClientVersion::DEFAULT_CLASSIC_UO).expect("decode");
            assert_eq!(decoded, ServerPacket::SkillsExt(chunk.clone()));
            if let SkillsExtServer::CatalogChunk {
                catalog_hash,
                decay_floor_tenths,
                chunk_index,
                chunk_count,
                domains,
                skills,
            } = chunk
            {
                assert_eq!(*catalog_hash, cached.catalog_hash);
                assert_eq!(
                    *decay_floor_tenths,
                    SkillCatalog::embedded().decay_floor_tenths()
                );
                assert_eq!(usize::from(*chunk_index), idx);
                assert_eq!(usize::from(*chunk_count), cached.chunks.len());
                seen_domains.extend(domains.iter().cloned());
                seen_skills.extend(skills.iter().cloned());
            } else {
                panic!("expected CatalogChunk, got {chunk:?}");
            }
        }

        // A specialty that names no default to its trunk carries the trunk's provisional share,
        // so the client counts what the server counts.
        let meditation = SkillCatalog::embedded()
            .by_slug("meditacao_fluxo")
            .expect("meditation");
        let trunk = meditation.parent_id.expect("a specialty has a trunk");
        let sent = seen_skills
            .iter()
            .find(|skill| skill.id == meditation.id)
            .expect("meditation is sent");
        assert_eq!(
            sent.defaults,
            vec![WireSkillDefault {
                skill_id: trunk,
                factor_bps: TRUNK_DEFAULT_BPS,
            }]
        );

        assert_eq!(seen_domains.len(), expected_domains);
        assert_eq!(seen_skills.len(), expected_count);
        for (idx, skill) in seen_skills.iter().enumerate() {
            assert_eq!(usize::from(skill.id), idx);
        }
    }
}
