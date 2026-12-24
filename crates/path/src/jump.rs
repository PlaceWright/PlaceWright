//! Where an agent can jump to: up, over a gap, over something low, or down from a ledge.

use crate::graph::{split, stride, Graph, Near, Room, NONE, WAYS};
use crate::STEP;

/// How high a jump reaches, in studs: a little under the 7.2 of the default character.
pub(crate) const RISE: f32 = 6.5;

/// How far down one jumps, in studs.
pub(crate) const DROP: f32 = 20.0;

/// How far along the ground a jump is looked for, in studs. The deepest reaches no
/// further.
pub(crate) const FURTHEST: f32 = 11.5;

/// How many tiles away a jump and the room round where it lands can be.
pub(crate) fn tiles_near(room: &Room) -> i32 {
    let studs = FURTHEST.ceil() as i32 + 1 + room.reach();
    (studs + crate::TILE - 1) / crate::TILE
}

/// A jump from one floor to another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Jump {
    /// The cell it lands in and the height there.
    pub(crate) cell: [i32; 2],
    pub(crate) y: f32,
    /// How far along the ground.
    pub(crate) far: f32,
}

/// How far along the ground a jump goes that lands so much higher, or lower for less than
/// zero: that of the default character, at nine tenths of its speed.
fn range(rise: f32) -> f32 {
    const GRAVITY: f32 = 196.2;
    const SPEED: f32 = 14.4;
    let up = (2.0 * GRAVITY * 7.0f32).sqrt();
    let left = up * up - 2.0 * GRAVITY * rise;
    if left < 0.0 {
        return 0.0;
    }
    SPEED * (up + left.sqrt()) / GRAVITY
}

/// Whether nothing is in the way of a jump between two cells in one of the eight ways.
pub(crate) fn is_clear(
    near: &Near,
    room: &Room,
    from: ([i32; 2], f32),
    to: ([i32; 2], f32),
) -> bool {
    let ([x, z], y) = from;
    let way = [to.0[0] - x, to.0[1] - z];
    let count = way[0].abs().max(way[1].abs());
    let step = way.map(i32::signum);
    let over = (1..=count).all(|n| {
        let cell = [x + step[0] * n, z + step[1] * n];
        room.over(near, cell, y, y + RISE).is_some()
    });
    over && is_landed(near, room, y, to)
}

/// Whether an agent that comes at a height gets down to where it lands.
fn is_landed(near: &Near, room: &Room, from: f32, (cell, y): ([i32; 2], f32)) -> bool {
    y >= from - STEP || room.is_shaft(near, cell, y + STEP, from + room.height - 0.05)
}

/// The jumps from a floor of a tile, each way that is not walked. `open` gives the
/// heights of the floors over a cell where there is room, the highest first.
pub(crate) fn from(
    graph: &Graph,
    node: u32,
    near: &Near,
    room: &Room,
    mut open: impl FnMut([i32; 2], usize) -> Vec<f32>,
) -> Vec<Jump> {
    let mut found = Vec::new();
    let cell = graph.cell_of(node);
    let y = graph.floor(node).y;
    for (way, step) in WAYS.iter().enumerate() {
        if graph.nodes[node as usize].to[way] != NONE {
            continue;
        }
        let mut dropped = false;
        'way: for n in 1.. {
            let far = n as f32 * stride(way);
            let there = [cell[0] + step[0] * n, cell[1] + step[1] * n];
            if far > FURTHEST || room.over(near, there, y, y + RISE).is_none() {
                break;
            }
            let (tile, place) = split(there);
            for floor in open(tile, place) {
                let rise = floor - y;
                if !(-DROP..=RISE).contains(&rise) || far > range(rise) {
                    continue;
                }
                let down = rise < -STEP;
                if (down && dropped) || !is_landed(near, room, y, (there, floor)) {
                    continue;
                }
                found.push(Jump {
                    cell: there,
                    y: floor,
                    far,
                });
                if !down {
                    break 'way;
                }
                // Past where one drops there may be a ledge to jump to.
                dropped = true;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jump_reaches_less_far_the_higher_it_lands() {
        let far = [-DROP, 0.0, 4.0, RISE].map(range);
        assert!(far.windows(2).all(|pair| pair[0] > pair[1]), "{far:?}");
        assert!((7.0..8.0).contains(&far[1]) && far[0] < FURTHEST + 0.5);
        assert_eq!(range(8.0), 0.0);
    }
}
