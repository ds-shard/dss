//! Catalog ids of the skills the shard's code uses today (RFC-0046).
//!
//! The catalog itself, every skill with its domain, layer, attribute and defaults, lives only
//! in `data/skills.toml` and is read by `uo-world` (`skills_catalog`). Ids there are stable
//! (RFC-0046 invariant 2), so the few that code names are kept here as constants, where both
//! `uo-ecsr` and `uo-world` reach them; a `uo-world` test checks each against the catalog's
//! slug.
//!
//! Each constant says which skill of the 58-skill era (RFC-0015, `crate::SKILL_NAMES`) it
//! takes the place of in code. Saved values of those old skills are not carried over: the
//! owner chose to start every character's skills at zero (2026-12-24).

/// How many skills `data/skills.toml` holds: ids run from `0` to one less. `uo-ecsr` refuses
/// any other id; a `uo-world` test keeps this equal to the catalog's length, so adding a skill
/// there means raising it here.
pub const CATALOG_LEN: u16 = 262;

/// Where op-log records of the 58-skill era land: an old record's zero-based id `n` is read
/// back as `LEGACY_BASE + n`. Such an id names no catalog skill, and the world takes a gain or
/// a lock for it as changing nothing, so an old log replays to characters whose skills start
/// at zero, as saved snapshots of that era load (the owner's choice, 2026-12-24).
pub const LEGACY_BASE: u16 = 0xFF00;

/// The id an op-log record of the 58-skill era carries for its old skill `old`.
#[must_use]
pub const fn legacy(old: u8) -> u16 {
    LEGACY_BASE + old as u16
}

/// Whether `skill` is an old record's id ([`legacy`]), not a catalog skill.
#[must_use]
pub const fn is_legacy(skill: u16) -> bool {
    skill >= LEGACY_BASE
}

/// Whether `skill` names a catalog skill or one of the 58-skill era ([`legacy`]).
#[must_use]
pub const fn is_known(skill: u16) -> bool {
    if is_legacy(skill) {
        ((skill - LEGACY_BASE) as usize) < crate::SKILL_COUNT
    } else {
        skill < CATALOG_LEN
    }
}

/// `espadas_1m`, Espadas 1M: one-handed blades (was Swordsmanship).
pub const ESPADAS_1M: u16 = 0;
/// `espadas_2m`, Espadas de Duas Mãos (was Swordsmanship).
pub const ESPADAS_2M: u16 = 1;
/// `adagas_laminas_curtas`, Adagas & Lâminas Curtas: daggers, krysses and knives (was
/// Fencing or Swordsmanship).
pub const ADAGAS: u16 = 3;
/// `machados_1m`, Machados 1M (was Swordsmanship, or Mace Fighting for the war axe).
pub const MACHADOS_1M: u16 = 4;
/// `machados_pesados`, Machados Pesados: two-handed axes (was Swordsmanship).
pub const MACHADOS_PESADOS: u16 = 5;
/// `macas`, Maças: maces and clubs (was Mace Fighting).
pub const MACAS: u16 = 6;
/// `martelos_guerra`, Martelos de Guerra: war hammers, mauls and hammer picks (was Mace
/// Fighting).
pub const MARTELOS: u16 = 7;
/// `lancas`, Lanças: spears and forks (was Fencing).
pub const LANCAS: u16 = 8;
/// `alabardas_hastes`, Alabardas & Hastes: polearms (was Swordsmanship).
pub const ALABARDAS: u16 = 9;
/// `cajados_combate`, Cajados de Combate: staves (was Mace Fighting).
pub const CAJADOS: u16 = 10;
/// `briga`, Briga: bare hands (was Wrestling).
pub const BRIGA: u16 = 15;
/// `tatica_combate`, Tática de Combate (was Tactics).
pub const TATICA_COMBATE: u16 = 26;
/// `arremesso_tatil`, Arremesso Tátil de Frascos & Cargas (was Throwing).
pub const ARREMESSO_TATIL: u16 = 36;
/// `furtividade_sombras`, Furtividade nas Sombras (was Hiding).
pub const FURTIVIDADE_SOMBRAS: u16 = 62;
/// `meditacao_fluxo`, Meditação & Fluxo Arcano (was Meditation).
pub const MEDITACAO_FLUXO: u16 = 113;
/// `bestiario_feras`, Bestiário: Feras (was Animal Lore, beside Veterinary).
pub const BESTIARIO_FERAS: u16 = 149;
/// `mineracao_comum`, Mineração Comum (was Mining).
pub const MINERACAO_COMUM: u16 = 154;
/// `corte_madeira`, Corte de Madeira (was Lumberjacking).
pub const CORTE_MADEIRA: u16 = 157;
/// `fundicao_aco`, Fundição de Aço: smelting (was Mining, at the forge).
pub const FUNDICAO_ACO: u16 = 159;
/// `forja_laminas`, Forja de Lâminas: the smith's craft (was Blacksmithy).
pub const FORJA_LAMINAS: u16 = 163;
/// `carpintaria`, Carpintaria (was Carpentry).
pub const CARPINTARIA: u16 = 169;
/// `alquimia_agua_magica`, Alquimia de Água Mágica (was Alchemy).
pub const ALQUIMIA_AGUA_MAGICA: u16 = 180;
/// `primeiros_socorros`, Primeiros Socorros: bandages on people (was Healing).
pub const PRIMEIROS_SOCORROS: u16 = 196;
/// `diagnostico_medico`, Diagnóstico Médico (was Anatomy, beside Healing).
pub const DIAGNOSTICO_MEDICO: u16 = 197;
/// `doma_montarias`, Doma de Montarias (was Animal Taming).
pub const DOMA_MONTARIAS: u16 = 202;
/// `veterinaria`, Veterinária: bandages on animals (was Veterinary).
pub const VETERINARIA: u16 = 211;

/// Every constant above with its catalog slug, for the check against `data/skills.toml`.
pub const NAMED: [(u16, &str); 26] = [
    (ESPADAS_1M, "espadas_1m"),
    (ESPADAS_2M, "espadas_2m"),
    (ADAGAS, "adagas_laminas_curtas"),
    (MACHADOS_1M, "machados_1m"),
    (MACHADOS_PESADOS, "machados_pesados"),
    (MACAS, "macas"),
    (MARTELOS, "martelos_guerra"),
    (LANCAS, "lancas"),
    (ALABARDAS, "alabardas_hastes"),
    (CAJADOS, "cajados_combate"),
    (BRIGA, "briga"),
    (TATICA_COMBATE, "tatica_combate"),
    (ARREMESSO_TATIL, "arremesso_tatil"),
    (FURTIVIDADE_SOMBRAS, "furtividade_sombras"),
    (MEDITACAO_FLUXO, "meditacao_fluxo"),
    (BESTIARIO_FERAS, "bestiario_feras"),
    (MINERACAO_COMUM, "mineracao_comum"),
    (CORTE_MADEIRA, "corte_madeira"),
    (FUNDICAO_ACO, "fundicao_aco"),
    (FORJA_LAMINAS, "forja_laminas"),
    (CARPINTARIA, "carpintaria"),
    (ALQUIMIA_AGUA_MAGICA, "alquimia_agua_magica"),
    (PRIMEIROS_SOCORROS, "primeiros_socorros"),
    (DIAGNOSTICO_MEDICO, "diagnostico_medico"),
    (DOMA_MONTARIAS, "doma_montarias"),
    (VETERINARIA, "veterinaria"),
];

/// The catalog skill that stands for the 58-skill era's skill `legacy` (zero-based OSI id)
/// where a classic surface still speaks those ids: the creation screen's starting skills, the
/// classic skill window (`0x3A`) and creature rules written with the old names. `None` for an
/// old skill with no catalog skill in code yet; such values are dropped.
#[must_use]
pub const fn from_legacy(legacy: u8) -> Option<u16> {
    Some(match legacy {
        0 => ALQUIMIA_AGUA_MAGICA,
        1 => DIAGNOSTICO_MEDICO,
        2 => BESTIARIO_FERAS,
        7 => FORJA_LAMINAS,
        11 => CARPINTARIA,
        17 => PRIMEIROS_SOCORROS,
        21 => FURTIVIDADE_SOMBRAS,
        27 => TATICA_COMBATE,
        35 => DOMA_MONTARIAS,
        39 => VETERINARIA,
        40 => ESPADAS_1M,
        41 => MACAS,
        42 => ADAGAS,
        43 => BRIGA,
        44 => CORTE_MADEIRA,
        45 => MINERACAO_COMUM,
        46 => MEDITACAO_FLUXO,
        57 => ARREMESSO_TATIL,
        _ => return None,
    })
}

/// The 58-skill era's id that shows `skill` in the classic skill window, the reverse of
/// [`from_legacy`]; `None` for a catalog skill the classic window has no row for.
#[must_use]
pub fn to_legacy(skill: u16) -> Option<u8> {
    (0..58_u8).find(|&legacy| from_legacy(legacy) == Some(skill))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_ids_map_both_ways_and_no_two_old_skills_share_a_catalog_skill() {
        for legacy in 0..58_u8 {
            if let Some(skill) = from_legacy(legacy) {
                assert_eq!(to_legacy(skill), Some(legacy), "old skill {legacy}");
            }
        }
        assert_eq!(from_legacy(43), Some(BRIGA));
        assert_eq!(
            from_legacy(25),
            None,
            "Magery has no catalog skill in code yet"
        );
        assert_eq!(to_legacy(LANCAS), None);
    }
}
