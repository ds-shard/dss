//! What the commands of the Labyrinth do to the world: cycles, floors, gates and rifts.

use super::*;
use uo_ecsr::LabyrinthCmd;

/// Applies `change`, which `command` holds, to `world`: see [`super::execute`].
pub(super) fn execute(
    world: &mut EcsrWorld,
    rules: CommandRules<'_>,
    command: &GameCommand,
    change: &LabyrinthCmd,
) -> Result<Option<Serial>, CommandRejection> {
    match change {
        LabyrinthCmd::StartLabyrinthCycle {
            cycle_id,
            plaza,
            blue_at,
            red_at,
            floor1_seed,
        } => world
            .start_labyrinth_cycle(
                uo_ecsr::LabyrinthStart {
                    cycle_id: *cycle_id,
                    plaza: *plaza,
                    blue_at: *blue_at,
                    red_at: *red_at,
                    floor1_seed: *floor1_seed,
                },
                rules.tick,
            )
            .map(Some)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::SetPortalState { portal, open } => world
            .set_portal_open(*portal, *open)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::StandDescent { at } => world
            .stand_descent(*at)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::StandAscent { at } => world
            .stand_ascent(*at)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::ClearFloor { facet } => world
            .clear_floor(*facet)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::EnterPortal {
            mobile,
            portal,
            dest_pos,
        } => world
            .enter_portal(*mobile, *portal, *dest_pos, rules.tick)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::ExpelFloor {
            facet,
            to_facet,
            to_pos,
        } => world
            .expel_floor(*facet, *to_facet, *to_pos, rules.tick)
            .map(|_| None)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::OpenRift {
            explorer,
            at,
            cost_stones,
            paid,
        } => world
            .open_rift(*explorer, *at, *cost_stones, paid, rules.tick)
            .map(Some)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::CloseRift { portal } => world
            .close_rift(*portal)
            .map(|()| None)
            .map_err(|err| failed(command, &err)),
        LabyrinthCmd::OpenRiftExit { facet, at, far_end } => world
            .open_rift_exit(*facet, *at, *far_end, rules.tick)
            .map(Some)
            .map_err(|err| failed(command, &err)),
    }
}
