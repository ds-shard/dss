//! What the commands of dragging and wearing things do to the world.

use super::*;

/// Applies `change`, which `command` holds, to `world`: see [`super::execute`].
pub(super) fn execute(
    world: &mut EcsrWorld,
    command: &GameCommand,
    change: &DragCmd,
) -> Result<Option<Serial>, CommandRejection> {
    match change {
        DragCmd::SwapWorn {
            mobile,
            item,
            layer,
            off,
        } => world
            .swap_worn(*mobile, *item, *layer, off)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
    }
}
