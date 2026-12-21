//! Essences and stones (RFC-0033 §3): the essences creatures leave behind, the explorers who
//! absorb and tame them, and the magic and fragment stones.
//!
//! An essence kind is an `IsA` prefab owning [`EssenceProps`] (`Essence_Goblin_Green`); a drop
//! is an item of that kind lying on the ground with an [`EssenceDrop`]. Absorbing one takes it
//! off the ground and ties it to its explorer by a non-fragmenting `(AbsorbedEssence, essence)`
//! pair that carries its taming. Every change here is a world fact, and the shard's rules (how
//! fast taming goes, what a temple charges) arrive as arguments.

use super::*;
use crate::components::{
    AbsorbedEssence, ESSENCE_TAMING_MAX, EssenceDrop, EssenceProps, FragmentStone, GRADE_HIGHEST,
    GRADE_LOWEST, MagicStone,
};

/// Gives the essence relation its Flecs traits; `EcsrWorld::new` calls it once.
pub(super) fn register_components(world: &World) {
    world
        .component::<AbsorbedEssence>()
        .add(flecs::DontFragment);
}

impl EcsrWorld {
    /// Defines essence kind `name` (RFC-0033 §3.1): a prefab its drops share, with `props`,
    /// the `graphic` and `hue` a drop shows, and the name "an essence".
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] for a bad name or a grade outside 9..=1, before anything
    /// changes.
    pub fn define_essence(
        &mut self,
        name: &str,
        props: EssenceProps,
        graphic: u16,
        hue: u16,
    ) -> Result<(), EcsrError> {
        if !(GRADE_HIGHEST..=GRADE_LOWEST).contains(&props.grade) {
            return Err(EcsrError::InvalidPrefab(format!(
                "essence {name} has grade {}, outside {GRADE_LOWEST}..={GRADE_HIGHEST}",
                props.grade
            )));
        }
        self.define_prefab(
            name,
            &[
                SnapshotComponent::Body(Body(graphic)),
                SnapshotComponent::EssenceProps(props),
                SnapshotComponent::Hue(Hue(hue)),
                SnapshotComponent::Name(Name("an essence".to_string())),
            ],
        )
    }

    /// Defines `item_type`, an item type of magic stones of `grade` (RFC-0033 §3.1).
    ///
    /// # Errors
    /// [`EcsrError::InvalidPrefab`] for a grade outside `1..=9`, and the errors of
    /// [`Self::define_item_type`].
    pub fn define_magic_stone(
        &mut self,
        item_type: &str,
        look: (&str, u16, u16, u16),
        grade: u8,
    ) -> Result<(), EcsrError> {
        if !(GRADE_HIGHEST..=GRADE_LOWEST).contains(&grade) {
            return Err(EcsrError::InvalidPrefab(format!(
                "magic stone {item_type} has grade {grade}, outside {GRADE_LOWEST}..={GRADE_HIGHEST}"
            )));
        }
        let (name, graphic, hue, weight) = look;
        self.define_item_type(
            item_type,
            &[
                SnapshotComponent::Name(Name(name.to_string())),
                SnapshotComponent::Body(Body(graphic)),
                SnapshotComponent::Hue(Hue(hue)),
                SnapshotComponent::Weight(Weight(weight)),
                SnapshotComponent::MagicStone(MagicStone { grade }),
            ],
        )
    }

    /// What essence `serial` grants, shared from its kind, if it is an essence.
    #[must_use]
    pub fn essence_props(&self, serial: Serial) -> Option<EssenceProps> {
        let id = self.by_serial.get(&serial)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&EssenceProps>(|props| *props)
    }

    /// The essence lying on the ground as `serial`, if it is one: when it fades.
    #[must_use]
    pub fn essence_drop(&self, serial: Serial) -> Option<EssenceDrop> {
        let id = self.by_serial.get(&serial)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&EssenceDrop>(|drop| *drop)
    }

    /// Every essence lying on the ground, by serial: what the fading planner reads.
    #[must_use]
    pub fn essence_drops(&self) -> Vec<(Serial, EssenceDrop)> {
        let mut out = Vec::new();
        self.queries
            .essence_drops
            .each(|(serial, drop)| out.push((serial.0, *drop)));
        out.sort_by_key(|(serial, _)| *serial);
        out
    }

    /// Lays an essence of kind `prefab` on the ground at `pos` of `facet`, to fade at
    /// `expires_tick` (RFC-0033 §3.2). Returns the new item.
    ///
    /// # Errors
    /// An error if no prefab is named `prefab`, it is not an essence kind, or `pos` lies off
    /// `facet`; nothing changes then.
    pub fn spawn_essence_drop(
        &mut self,
        prefab: &str,
        facet: Facet,
        pos: Point3D,
        expires_tick: u64,
    ) -> Result<Serial, EcsrError> {
        let &prefab_id = self
            .prefabs
            .get(prefab)
            .ok_or_else(|| EcsrError::UnknownPrefab(prefab.to_string()))?;
        if !self.world.entity_from_id(prefab_id).has(EssenceProps::id()) {
            return Err(DungeonRefusal::NotAnEssenceKind(prefab.to_string()).into());
        }
        self.facet_entity(facet, pos)?;
        let serial = self.serials.alloc_item()?;
        let id = self.spawn_entity(serial, false, Some(prefab));
        self.set_component(
            serial,
            id,
            SnapshotComponent::EssenceDrop(EssenceDrop { expires_tick }),
        );
        self.place_item_on_ground(serial, facet, pos)?;
        Ok(serial)
    }

    /// The essences `explorer` holds, by serial, with their taming.
    ///
    /// # Errors
    /// An error if `explorer` is not a mobile.
    pub fn held_essences(
        &self,
        explorer: Serial,
    ) -> Result<Vec<(Serial, AbsorbedEssence)>, EcsrError> {
        let id = self.require_mobile(explorer)?;
        // A non-fragmenting pair that carries data reads through a query, as for kill counts.
        let mut held = Vec::new();
        self.world
            .query::<()>()
            .with((AbsorbedEssence::id(), flecs::Wildcard::ID))
            .set_src(id)
            .build()
            .run(|mut it| {
                while it.next() {
                    let essence_id = it.pair(0).second_id().id();
                    let absorbed = it.field_at::<AbsorbedEssence>(0, 0usize);
                    if let Some(serial) = self.serial_of(essence_id) {
                        held.push((serial, *absorbed));
                    }
                }
            });
        held.sort_by_key(|(serial, _)| *serial);
        Ok(held)
    }

    /// `explorer` absorbs the essence lying as `essence` at tick `now` (RFC-0033 §3.1): it
    /// takes one of its essence places (as many as its level) and pays the essence's soul cost
    /// from its soul power. The essence leaves the ground. Returns the soul power left.
    ///
    /// # Errors
    /// An error if `explorer` cannot act, `essence` is not an essence on the ground, every
    /// place is taken, or its soul power is short; nothing changes then.
    pub fn absorb_essence(
        &mut self,
        explorer: Serial,
        essence: Serial,
        now: u64,
    ) -> Result<u16, EcsrError> {
        let id = self.require_standing(explorer)?;
        let essence_id = self.lookup_id(essence)?;
        let props = self
            .essence_props(essence)
            .filter(|_| self.essence_drop(essence).is_some())
            .ok_or(DungeonRefusal::NotAnEssenceDrop(essence))?;
        let mut progress = self.explorer_progress(explorer)?;
        let held = self.held_essences(explorer)?.len();
        if held >= usize::from(progress.level) {
            return Err(DungeonRefusal::EssencePlacesFull {
                explorer,
                places: progress.level,
            }
            .into());
        }
        if progress.soul_power < props.soul_cost {
            return Err(DungeonRefusal::SoulPowerShort {
                explorer,
                needed: props.soul_cost,
                left: progress.soul_power,
            }
            .into());
        }
        progress.soul_power -= props.soul_cost;
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        self.detach(essence, essence_id);
        self.remove_component(essence, essence_id, ComponentKind::EssenceDrop);
        self.relate_with_data(
            explorer,
            id,
            RelationKind::AbsorbedEssence,
            essence_id,
            Some(RelationData::AbsorbedEssence(AbsorbedEssence {
                taming_progress: 0,
                absorbed_tick: now,
            })),
        );
        Ok(progress.soul_power)
    }

    /// Tames the essence `explorer` holds by `delta`, up to [`ESSENCE_TAMING_MAX`] (RFC-0033
    /// §3.1; the Essence Taming skill sets the pace). Returns its taming after.
    ///
    /// # Errors
    /// An error if `explorer` does not hold `essence`, `delta` is 0, or it is fully tamed.
    pub fn advance_essence_taming(
        &mut self,
        explorer: Serial,
        essence: Serial,
        delta: u16,
    ) -> Result<u16, EcsrError> {
        let (id, essence_id, mut absorbed) = self.require_held(explorer, essence)?;
        if delta == 0 || absorbed.taming_progress >= ESSENCE_TAMING_MAX {
            return Err(DungeonRefusal::TamingStill { explorer, essence }.into());
        }
        absorbed.taming_progress = absorbed
            .taming_progress
            .saturating_add(delta)
            .min(ESSENCE_TAMING_MAX);
        self.relate_with_data(
            explorer,
            id,
            RelationKind::AbsorbedEssence,
            essence_id,
            Some(RelationData::AbsorbedEssence(absorbed)),
        );
        Ok(absorbed.taming_progress)
    }

    /// Takes the essence `explorer` holds out of it, as a temple does for a fee the shard
    /// takes (RFC-0033 §7 front 7): its soul cost comes back and the essence is gone.
    ///
    /// # Errors
    /// An error if `explorer` cannot act or does not hold `essence`.
    pub fn remove_essence(&mut self, explorer: Serial, essence: Serial) -> Result<(), EcsrError> {
        self.require_standing(explorer)?;
        let (id, essence_id, _) = self.require_held(explorer, essence)?;
        let cost = self
            .essence_props(essence)
            .map_or(0, |props| props.soul_cost);
        let mut progress = self.explorer_progress(explorer)?;
        progress.soul_power = progress
            .soul_power
            .saturating_add(cost)
            .min(progress.soul_power_max.max(progress.soul_power));
        self.set_component(explorer, id, SnapshotComponent::ExplorerProgress(progress));
        remove_relation(
            self.world.entity_from_id(id),
            RelationKind::AbsorbedEssence,
            essence_id,
        );
        self.record(Fact::RemoveRelation(SnapshotRelation {
            subject: explorer,
            kind: RelationKind::AbsorbedEssence,
            target: RelationTarget::Entity(essence),
            data: None,
        }));
        self.despawn(essence)
    }

    /// The fragment stone `item` is, if it is one.
    #[must_use]
    pub fn fragment_stone(&self, item: Serial) -> Option<FragmentStone> {
        let id = self.by_serial.get(&item)?;
        self.world
            .entity_from_id(*id)
            .try_get::<&FragmentStone>(|stone| *stone)
    }

    /// Makes `item` a fragment stone with `stone`'s charges and reach (RFC-0033 §3.1); a
    /// reading spends a charge through the same call.
    ///
    /// # Errors
    /// An error if `item` is not an item.
    pub fn set_fragment_stone(
        &mut self,
        item: Serial,
        stone: FragmentStone,
    ) -> Result<(), EcsrError> {
        let id = self.require_item(item)?;
        self.set_component(item, id, SnapshotComponent::FragmentStone(stone));
        Ok(())
    }

    /// `mobile` reads the past with the fragment stone `stone` it carries, from `target_tick`
    /// up to `now` (RFC-0033 §3.2): one charge is spent. What the stone shows is read from the
    /// op-log by the shard and is no part of the world.
    ///
    /// # Errors
    /// An error if `mobile` cannot act, `stone` is no fragment stone it carries, the stone is
    /// spent, or `target_tick` is not between the stone's reach back and `now`.
    pub fn inspect_fragment_stone(
        &mut self,
        mobile: Serial,
        stone: Serial,
        target_tick: u64,
        now: u64,
    ) -> Result<FragmentStone, EcsrError> {
        self.require_standing(mobile)?;
        let item = self.require_item(stone)?;
        let mut fragment = self
            .fragment_stone(stone)
            .ok_or(DungeonRefusal::NotAFragmentStone(stone))?;
        if !matches!(self.item_root(stone)?, ItemRoot::Worn { mobile: holder, .. } if holder == mobile)
        {
            return Err(DungeonRefusal::NotCarried {
                mobile,
                item: stone,
            }
            .into());
        }
        if fragment.charges == 0 {
            return Err(DungeonRefusal::StoneSpent(stone).into());
        }
        let earliest = now.saturating_sub(fragment.lookback_ticks);
        if target_tick < earliest || target_tick > now {
            return Err(DungeonRefusal::BeyondLookback {
                target_tick,
                earliest,
                now,
            }
            .into());
        }
        fragment.charges -= 1;
        self.set_component(stone, item, SnapshotComponent::FragmentStone(fragment));
        Ok(fragment)
    }

    /// What the essence queries say about `serial`, for [`Self::query_view`].
    pub(super) fn essence_view(&self, serial: Serial) -> String {
        format!(
            "essence {:?} {:?} {:?} {:?}",
            self.essence_props(serial),
            self.essence_drop(serial),
            self.held_essences(serial).ok(),
            self.fragment_stone(serial),
        )
    }

    /// `explorer`'s entity, `essence`'s, and the absorption `explorer` holds it by.
    fn require_held(
        &self,
        explorer: Serial,
        essence: Serial,
    ) -> Result<(Entity, Entity, AbsorbedEssence), EcsrError> {
        let id = self.require_mobile(explorer)?;
        let essence_id = self.lookup_id(essence)?;
        let absorbed = self
            .read_pair_data::<AbsorbedEssence>(id, essence_id)
            .ok_or(DungeonRefusal::NotHeld { explorer, essence })?;
        Ok((id, essence_id, absorbed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{EssenceColor, ExplorerProgress};

    const AT: Point3D = Point3D::new(100, 100, 0);

    fn goblin(soul_cost: u16) -> EssenceProps {
        EssenceProps {
            grade: 9,
            color: EssenceColor::Green,
            is_guardian: false,
            passive_id: 7,
            active_ids: [21, 0, 0, 0],
            soul_cost,
        }
    }

    fn world() -> (EcsrWorld, Serial) {
        let mut w = EcsrWorld::new();
        w.define_essence("Essence_Goblin_Green", goblin(0), 0x1F19, 0x0044)
            .unwrap_or_else(|e| panic!("define: {e}"));
        w.define_essence("Essence_Ghoul_Black", goblin(5), 0x1F19, 0x0455)
            .unwrap_or_else(|e| panic!("define: {e}"));
        let explorer = w
            .spawn_mobile("Ann", Some("Human"), Facet::Felucca, AT, None)
            .unwrap_or_else(|e| panic!("spawn: {e}"));
        (w, explorer)
    }

    fn refusal(err: EcsrError) -> DungeonRefusal {
        match err {
            EcsrError::Dungeon(refusal) => refusal,
            other => panic!("not a dungeon refusal: {other}"),
        }
    }

    #[test]
    fn a_drop_is_absorbed_tamed_and_taken_out() {
        let (mut w, ann) = world();
        let drop = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        assert_eq!(
            w.essence_props(drop),
            Some(goblin(0)),
            "shared from its kind"
        );
        assert_eq!(
            w.essence_drops(),
            vec![(
                drop,
                EssenceDrop {
                    expires_tick: 5_000
                }
            )]
        );
        assert!(w.grid().contains(drop), "it lies on the ground");

        w.absorb_essence(ann, drop, 10)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        assert!(w.essence_drops().is_empty());
        assert!(!w.grid().contains(drop), "absorbed, it is off the ground");
        assert_eq!(
            w.held_essences(ann).ok(),
            Some(vec![(
                drop,
                AbsorbedEssence {
                    taming_progress: 0,
                    absorbed_tick: 10
                }
            )])
        );

        let second = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        assert_eq!(
            refusal(
                w.absorb_essence(ann, second, 11)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::EssencePlacesFull {
                explorer: ann,
                places: 1
            },
            "level 1 holds one essence"
        );

        assert_eq!(w.advance_essence_taming(ann, drop, 600), Ok(600));
        assert_eq!(
            w.advance_essence_taming(ann, drop, 600),
            Ok(ESSENCE_TAMING_MAX)
        );
        assert!(
            w.advance_essence_taming(ann, drop, 1).is_err(),
            "fully tamed"
        );
        w.remove_essence(ann, drop)
            .unwrap_or_else(|e| panic!("remove: {e}"));
        assert_eq!(w.held_essences(ann).ok(), Some(Vec::new()));
        assert!(!w.contains(drop), "a taken-out essence is gone");
        w.absorb_essence(ann, second, 12)
            .unwrap_or_else(|e| panic!("absorb the second: {e}"));
    }

    #[test]
    fn soul_power_pays_for_an_essence() {
        let (mut w, ann) = world();
        let ghoul = w
            .spawn_essence_drop("Essence_Ghoul_Black", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        let id = w.lookup_id(ann).unwrap_or_else(|e| panic!("{e}"));
        w.set_component(
            ann,
            id,
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                soul_power: 4,
                ..ExplorerProgress::NEW
            }),
        );
        assert_eq!(
            refusal(
                w.absorb_essence(ann, ghoul, 1)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::SoulPowerShort {
                explorer: ann,
                needed: 5,
                left: 4
            }
        );
        w.set_component(
            ann,
            id,
            SnapshotComponent::ExplorerProgress(ExplorerProgress {
                soul_power: 8,
                soul_power_max: 8,
                ..ExplorerProgress::NEW
            }),
        );
        assert_eq!(w.absorb_essence(ann, ghoul, 2), Ok(3));
        w.remove_essence(ann, ghoul)
            .unwrap_or_else(|e| panic!("remove: {e}"));
        assert_eq!(
            w.explorer_progress(ann).map(|p| p.soul_power),
            Ok(8),
            "the soul cost comes back"
        );
        assert!(matches!(
            refusal(
                w.spawn_essence_drop("Human", Facet::Felucca, AT, 1)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NotAnEssenceKind(_)
        ));
    }

    #[test]
    fn a_reading_spends_a_charge_of_a_carried_stone() {
        let (mut w, ann) = world();
        let stone = w
            .spawn_item("a fragment stone", None, Some(0x1F1C))
            .unwrap_or_else(|e| panic!("stone: {e}"));
        let reach = |w: &mut EcsrWorld, target_tick| {
            w.inspect_fragment_stone(ann, stone, target_tick, 10_000)
        };
        assert!(matches!(
            refusal(reach(&mut w, 9_000).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::NotAFragmentStone(_)
        ));
        w.set_fragment_stone(
            stone,
            FragmentStone {
                charges: 1,
                lookback_ticks: 6_000,
            },
        )
        .unwrap_or_else(|e| panic!("fragment: {e}"));
        assert!(matches!(
            refusal(reach(&mut w, 9_000).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::NotCarried { .. }
        ));
        let pack = w
            .spawn_item("a backpack", None, Some(0x0E75))
            .unwrap_or_else(|e| panic!("pack: {e}"));
        w.equip_item(pack, ann, Layer::Backpack)
            .unwrap_or_else(|e| panic!("equip: {e}"));
        w.put_in_container(stone, pack)
            .unwrap_or_else(|e| panic!("put: {e}"));
        for too_far in [3_999, 10_001] {
            assert!(matches!(
                refusal(reach(&mut w, too_far).err().unwrap_or_else(|| panic!())),
                DungeonRefusal::BeyondLookback {
                    earliest: 4_000,
                    ..
                }
            ));
        }
        let left = reach(&mut w, 4_000).unwrap_or_else(|e| panic!("read: {e}"));
        assert_eq!(left.charges, 0);
        assert_eq!(w.fragment_stone(stone).map(|s| s.charges), Some(0));
        assert!(matches!(
            refusal(reach(&mut w, 9_000).err().unwrap_or_else(|| panic!())),
            DungeonRefusal::StoneSpent(_)
        ));
    }

    #[test]
    fn a_magic_stone_type_has_a_grade_and_its_piles_count() {
        let (mut w, _) = world();
        assert!(
            w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), 10)
                .is_err()
        );
        w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), 9)
            .unwrap_or_else(|e| panic!("define: {e}"));
        assert!(w.is_item_type("MagicStone"));
        assert!(w.is_spawnable_item("MagicStone"));
        let pile = w
            .spawn_ground_item("MagicStone", Facet::Felucca, AT, 5, None)
            .unwrap_or_else(|e| panic!("pile: {e}"));
        assert!(w.is_magic_stone(pile));
    }

    #[test]
    fn essences_and_stones_survive_a_snapshot() {
        let (mut w, ann) = world();
        let held = w
            .spawn_essence_drop("Essence_Goblin_Green", Facet::Felucca, AT, 5_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        w.absorb_essence(ann, held, 3)
            .unwrap_or_else(|e| panic!("absorb: {e}"));
        w.advance_essence_taming(ann, held, 40)
            .unwrap_or_else(|e| panic!("tame: {e}"));
        let lying = w
            .spawn_essence_drop("Essence_Ghoul_Black", Facet::Felucca, AT, 6_000)
            .unwrap_or_else(|e| panic!("drop: {e}"));
        let stone = w
            .spawn_item("a fragment stone", None, Some(0x1F1C))
            .unwrap_or_else(|e| panic!("stone: {e}"));
        w.set_fragment_stone(
            stone,
            FragmentStone {
                charges: 3,
                lookback_ticks: 72_000,
            },
        )
        .unwrap_or_else(|e| panic!("fragment: {e}"));
        let restored =
            EcsrWorld::from_snapshot(&w.snapshot()).unwrap_or_else(|e| panic!("restore: {e}"));
        assert_eq!(restored.snapshot(), w.snapshot());
        assert_eq!(restored.query_view(), w.query_view());
        assert_eq!(restored.held_essences(ann), w.held_essences(ann));
        assert_eq!(restored.essence_drop(lying), w.essence_drop(lying));
    }
}
