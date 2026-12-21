//! The annual residence tax (RFC-0033 §9): the Crown assesses each explorer once a residence
//! year, and the debt is a `(Owes, polity)` pair paid down in magic stones.
//!
//! When a year has passed and what the tax is are shard rules: they arrive as arguments, so a
//! replayed command does the same thing.

use super::*;
use crate::command::{SocialRelation, UnitsTaken};

impl EcsrWorld {
    /// The polity `polity` assesses the explorer `resident` `amount` magic stones, added to
    /// what it already owes. Returns what it owes now.
    ///
    /// # Errors
    /// An error if `polity` is not a polity, `resident` is not an explorer or `amount` is 0.
    pub fn assess_annual_tax(
        &mut self,
        polity: Serial,
        resident: Serial,
        amount: u32,
    ) -> Result<u32, EcsrError> {
        self.require_polity(polity)?;
        if amount == 0 || !self.is_explorer(resident) {
            return Err(DungeonRefusal::NotTaxed { resident, amount }.into());
        }
        let owed = self
            .owes(resident, polity)?
            .unwrap_or(0)
            .saturating_add(amount);
        self.set_social_relation(resident, polity, SocialRelation::Owes(owed))?;
        Ok(owed)
    }

    /// `resident` pays `amount` of its tax to `polity` with the magic stone units `paid` it
    /// carries. Returns what it still owes; a debt paid off is gone.
    ///
    /// # Errors
    /// An error if `resident` cannot act, `polity` is not a polity, `amount` is 0 or more than
    /// it owes, or `paid` is not exactly `amount` magic stones it carries; nothing changes then.
    pub fn pay_tax(
        &mut self,
        resident: Serial,
        polity: Serial,
        amount: u32,
        paid: &[UnitsTaken],
    ) -> Result<u32, EcsrError> {
        self.require_standing(resident)?;
        self.require_polity(polity)?;
        let owed = self.owes(resident, polity)?.unwrap_or(0);
        if amount == 0 || amount > owed {
            return Err(DungeonRefusal::TaxNotOwed {
                resident,
                owed,
                amount,
            }
            .into());
        }
        self.take_stones(resident, amount, paid)?;
        let left = owed - amount;
        if left == 0 {
            self.remove_social_relation(resident, polity, RelationKind::Owes)?;
        } else {
            self.set_social_relation(resident, polity, SocialRelation::Owes(left))?;
        }
        Ok(left)
    }

    /// Takes `amount` magic stones from `owner` as the units `paid`: every pile one it carries,
    /// of magic stones, and the units adding up to `amount`. Nothing changes on a refusal.
    pub(super) fn take_stones(
        &mut self,
        owner: Serial,
        amount: u32,
        paid: &[UnitsTaken],
    ) -> Result<(), EcsrError> {
        let piles: Vec<(Serial, u16)> = paid.iter().map(|t| (t.pile, t.amount)).collect();
        self.check_units(owner, &piles)?;
        if let Some(taken) = paid.iter().find(|t| !self.is_magic_stone(t.pile)) {
            return Err(DungeonRefusal::NotAStone(taken.pile).into());
        }
        let stones: u32 = paid.iter().map(|t| u32::from(t.amount)).sum();
        if stones != amount {
            return Err(DungeonRefusal::StonesShort {
                paid: stones,
                fee: amount,
            }
            .into());
        }
        self.take_units(&piles)
    }

    fn require_polity(&self, polity: Serial) -> Result<(), EcsrError> {
        match self.collective(polity) {
            Ok(Some(collective)) if collective.kind == "polity" => Ok(()),
            _ => Err(DungeonRefusal::NotAPolity(polity).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crown_assesses_explorers_and_the_debt_is_paid_in_stones() {
        let mut w = EcsrWorld::new();
        let ann = w
            .spawn_mobile(
                "Ann",
                Some("Human"),
                Facet::Felucca,
                Point3D::new(10, 10, 0),
                None,
            )
            .unwrap_or_else(|e| panic!("ann: {e}"));
        let crown = w
            .spawn_collective("the Crown of Rafdonia", "polity")
            .unwrap_or_else(|e| panic!("crown: {e}"));
        let guild = w
            .spawn_collective("a guild", "guild")
            .unwrap_or_else(|e| panic!("guild: {e}"));
        let refusal = |err: EcsrError| match err {
            EcsrError::Dungeon(refusal) => refusal,
            other => panic!("not a dungeon refusal: {other}"),
        };
        assert!(matches!(
            refusal(
                w.assess_annual_tax(crown, ann, 250)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NotTaxed { .. }
        ));
        w.enlist_explorer(ann)
            .unwrap_or_else(|e| panic!("enlist: {e}"));
        assert!(matches!(
            refusal(
                w.assess_annual_tax(guild, ann, 250)
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::NotAPolity(_)
        ));
        assert_eq!(w.assess_annual_tax(crown, ann, 250).ok(), Some(250));
        assert_eq!(w.assess_annual_tax(crown, ann, 250).ok(), Some(500));

        w.define_magic_stone("MagicStone", ("magic stone", 0x0F10, 0, 0), 9)
            .unwrap_or_else(|e| panic!("stone: {e}"));
        let pack = w
            .spawn_item("a backpack", None, Some(0x0E75))
            .unwrap_or_else(|e| panic!("pack: {e}"));
        w.equip_item(pack, ann, Layer::Backpack)
            .unwrap_or_else(|e| panic!("equip: {e}"));
        let pile = w
            .spawn_item_in("MagicStone", pack, Point3D::new(40, 40, 0), 300, None)
            .unwrap_or_else(|e| panic!("pile: {e}"));
        let take = |amount| [UnitsTaken { pile, amount }];
        assert!(matches!(
            refusal(
                w.pay_tax(ann, crown, 600, &take(300))
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::TaxNotOwed { owed: 500, .. }
        ));
        assert!(matches!(
            refusal(
                w.pay_tax(ann, crown, 300, &take(200))
                    .err()
                    .unwrap_or_else(|| panic!())
            ),
            DungeonRefusal::StonesShort { .. }
        ));
        assert_eq!(w.pay_tax(ann, crown, 300, &take(300)).ok(), Some(200));
        assert_eq!(w.owes(ann, crown).ok(), Some(Some(200)));
        assert!(w.items_in_container(pack).unwrap_or_default().is_empty());
        let pile = w
            .spawn_item_in("MagicStone", pack, Point3D::new(40, 40, 0), 200, None)
            .unwrap_or_else(|e| panic!("pile: {e}"));
        assert_eq!(
            w.pay_tax(ann, crown, 200, &[UnitsTaken { pile, amount: 200 }])
                .ok(),
            Some(0)
        );
        assert_eq!(w.owes(ann, crown).ok(), Some(None), "paid off");
    }
}
