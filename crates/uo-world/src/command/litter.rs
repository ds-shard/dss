//! What the commands on what players leave on the ground do to the world.

use super::*;
use uo_ecsr::LitterCmd;

/// Applies `change`, which `command` holds, to `world`: see [`super::execute`].
pub(super) fn execute(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    command: &GameCommand,
    change: &LitterCmd,
) -> Result<Option<Serial>, CommandRejection> {
    match *change {
        LitterCmd::Leave { item, until_tick } => world.leave_as_litter(item, until_tick),
        LitterCmd::Decay { item } => world.decay_litter(item, rules.tick),
    }
    .map(|()| None)
    .map_err(|err| failed(command, &err))
}
