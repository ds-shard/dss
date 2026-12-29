//! What the commands of the economy do to the world: vendors, crafts, trades, taxes, repairs.

use super::*;

/// Applies `change`, which `command` holds, to `world`: see [`super::execute`].
pub(super) fn execute(
    world: &mut EcsrWorld,
    command: &GameCommand,
    change: &EconomyCmd,
) -> Result<Option<Serial>, CommandRejection> {
    match change {
        EconomyCmd::Buy {
            buyer,
            vendor,
            paid,
            into,
            wares,
        } => world
            .vendor_exchange(*buyer, *vendor, paid, *into, wares)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        EconomyCmd::Gather {
            mobile,
            item_type,
            amount,
            into,
            joins,
            at,
        } => world
            .gather(*mobile, item_type, *amount, *into, *joins, *at)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        EconomyCmd::Sell {
            seller,
            vendor,
            sold,
            into,
            paid,
        } => world
            .vendor_exchange(*seller, *vendor, sold, *into, paid)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        EconomyCmd::Trade { first, second } => world
            .trade(first, second)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        EconomyCmd::Craft { mobile, used, made } => world
            .craft(*mobile, used, made.as_ref())
            .map_err(|err| failed(command, &err)),
        EconomyCmd::AssessAnnualTax {
            polity,
            resident,
            amount,
        } => world
            .assess_annual_tax(*polity, *resident, *amount)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        EconomyCmd::PayTax {
            resident,
            polity,
            amount,
            paid,
        } => world
            .pay_tax(*resident, *polity, *amount, paid)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        EconomyCmd::RepairGear {
            mobile,
            item,
            cost_stones,
            paid,
        } => world
            .repair_gear(*mobile, *item, *cost_stones, paid)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
    }
}
