//! Decides what the tank does. The tank turns for free, so a match is a list of
//! moves and shots. Greedy and deterministic: always go for the cheapest wall next.

use crate::grid::{Grid, ROWS};
use std::collections::VecDeque;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Dir {
    Up,
    Right,
    Down,
    Left,
}

impl Dir {
    // The order is the tie-break for equal costs, keep it fixed.
    const ALL: [Dir; 4] = [Dir::Up, Dir::Right, Dir::Down, Dir::Left];
}

/// Both actions leave the tank facing `Dir`.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Action {
    /// Step one cell onto open floor.
    Move(Dir),
    /// One bullet, takes one hit point off the first wall in line.
    Fire(Dir),
}

#[derive(Debug, PartialEq)]
pub struct Plan {
    pub start: (usize, usize),
    pub actions: Vec<Action>,
}

pub type Cell = (usize, usize);

pub fn step(grid: &Grid, (col, row): Cell, dir: Dir) -> Option<Cell> {
    let (col, row) = match dir {
        Dir::Up => (col, row.checked_sub(1)?),
        Dir::Down => (col, row + 1),
        Dir::Left => (col.checked_sub(1)?, row),
        Dir::Right => (col + 1, row),
    };
    (col < grid.cols && row < ROWS).then_some((col, row))
}

/// The first wall a bullet fired from `from` in `dir` would hit.
pub fn first_wall(grid: &Grid, from: Cell, dir: Dir) -> Option<Cell> {
    let mut at = from;
    while let Some(next) = step(grid, at, dir) {
        if grid.level(next.0, next.1) > 0 {
            return Some(next);
        }
        at = next;
    }
    None
}

/// The tank spawns on the first open floor cell from the bottom of the leftmost column
/// that has one. With no floor at all, the bottom left cell is cleared for it.
fn spawn(grid: &mut Grid) -> Cell {
    for col in 0..grid.cols {
        for row in (0..ROWS).rev() {
            if grid.level(col, row) == 0 {
                return (col, row);
            }
        }
    }
    grid.clear(0, ROWS - 1);
    (0, ROWS - 1)
}

/// Shortest walk over open floor from `from`: distance and the move that reached each cell.
fn walk(grid: &Grid, from: Cell) -> (Vec<Option<u32>>, Vec<Option<Dir>>) {
    let index = |(col, row): Cell| col * ROWS + row;
    let mut dist = vec![None; grid.cols * ROWS];
    let mut came = vec![None; grid.cols * ROWS];
    dist[index(from)] = Some(0);
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        for dir in Dir::ALL {
            let Some(next) = step(grid, at, dir) else { continue };
            if grid.level(next.0, next.1) == 0 && dist[index(next)].is_none() {
                dist[index(next)] = Some(dist[index(at)].unwrap() + 1);
                came[index(next)] = Some(dir);
                queue.push_back(next);
            }
        }
    }
    (dist, came)
}

pub fn plan(grid: &Grid) -> Plan {
    let mut grid = grid.clone();
    let start = spawn(&mut grid);
    let mut at = start;
    let mut actions = Vec::new();

    while grid.walls_left() > 0 {
        let (dist, came) = walk(&grid, at);

        // Cheapest shot: walk to a cell with a clear line to a wall, then one bullet per hit point.
        let mut best: Option<(u32, Cell, Dir, Cell)> = None;
        for col in 0..grid.cols {
            for row in 0..ROWS {
                let Some(walked) = dist[col * ROWS + row] else { continue };
                for dir in Dir::ALL {
                    let Some(wall) = first_wall(&grid, (col, row), dir) else { continue };
                    let cost = walked + grid.level(wall.0, wall.1) as u32;
                    if best.map_or(true, |(c, ..)| cost < c) {
                        best = Some((cost, (col, row), dir, wall));
                    }
                }
            }
        }
        // Some floor cell always touches a wall while walls remain, because the grid is connected.
        let (_, firing_cell, dir, wall) = best.expect("a wall is always reachable");

        let mut walk_back = Vec::new();
        let mut cell = firing_cell;
        while let Some(dir) = came[cell.0 * ROWS + cell.1] {
            walk_back.push(Action::Move(dir));
            cell = match dir {
                Dir::Up => (cell.0, cell.1 + 1),
                Dir::Down => (cell.0, cell.1 - 1),
                Dir::Left => (cell.0 + 1, cell.1),
                Dir::Right => (cell.0 - 1, cell.1),
            };
        }
        actions.extend(walk_back.into_iter().rev());
        at = firing_cell;

        for _ in 0..grid.level(wall.0, wall.1) {
            actions.push(Action::Fire(dir));
        }
        grid.clear(wall.0, wall.1);
    }
    Plan { start, actions }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays the plan on the rules and checks it is legal and clears everything
    /// without a wasted bullet.
    fn replay(start: &Grid, plan: &Plan) {
        let mut grid = start.clone();
        if grid.level(plan.start.0, plan.start.1) > 0 {
            grid.clear(plan.start.0, plan.start.1);
        }
        let mut at = plan.start;
        for action in &plan.actions {
            match *action {
                Action::Move(dir) => {
                    at = step(&grid, at, dir).expect("moved off the grid");
                    assert_eq!(grid.level(at.0, at.1), 0, "moved into a wall");
                }
                Action::Fire(dir) => {
                    let wall = first_wall(&grid, at, dir).expect("bullet hit nothing");
                    grid.hit(wall.0, wall.1);
                }
            }
        }
        assert_eq!(grid.walls_left(), 0);
    }

    #[test]
    fn empty_grid_needs_no_actions() {
        let grid = Grid::from_text(".....\n.....\n.....\n.....\n.....\n.....\n.....");
        let plan = plan(&grid);
        assert_eq!(plan.start, (0, 6));
        assert!(plan.actions.is_empty());
    }

    #[test]
    fn shoots_a_wall_in_line_without_moving() {
        let grid = Grid::from_text(".....\n.....\n.....\n.....\n.....\n.....\n..2..");
        let plan = plan(&grid);
        // From the spawn at (0,6) the wall at (2,6) is already in line.
        assert_eq!(plan.actions, vec![Action::Fire(Dir::Right); 2]);
        replay(&grid, &plan);
    }

    #[test]
    fn tunnels_through_a_closed_in_tank() {
        // The tank spawns at (0,6) with walls all around the rest of the map.
        let grid = Grid::from_text("11111\n12321\n13431\n12321\n11111\n13331\n.4441");
        replay(&grid, &plan(&grid));
    }

    #[test]
    fn full_map_clears_and_is_deterministic() {
        let row = "4444444";
        let grid = Grid::from_text(&[row; ROWS].join("\n"));
        let first = plan(&grid);
        assert_eq!(first.start, (0, 6)); // no floor: the spawn cell is cleared
        replay(&grid, &first);
        assert_eq!(first, plan(&grid));
    }

    #[test]
    fn random_maps_always_clear() {
        let mut seed: u32 = 12345;
        let mut next = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        };
        for _ in 0..20 {
            let cols = 53;
            let text = (0..ROWS)
                .map(|_| {
                    (0..cols)
                        .map(|_| match next() % 6 {
                            0..=2 => '.',
                            n => char::from(b'0' + n - 2),
                        })
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n");
            let grid = Grid::from_text(&text);
            let plan = plan(&grid);
            replay(&grid, &plan);
        }
    }
}
