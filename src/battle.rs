//! The match: one player tank against enemy tanks on a tile lattice, simulated tick by tick.
//!
//! Every contribution is a wall tile with a free lane tile between neighbours. Tanks are 3x3
//! tiles, so the center of a tank is the center of a tile and its bullets fly along the lane
//! of that tile, straight out of the barrel. Tanks drive one tile at a time, bullets hit the
//! first wall or tank in the lane and cancel other bullets they meet. Tanks decide with a
//! small amount of strategy and a lot of imperfection, so shots miss, walls get opened and
//! the match differs from seed to seed. The yellow player tank is the sharpest of them.

use crate::grid::{Grid, ROWS};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

pub const TICKS: u32 = 1500; // 75 seconds at 20 ticks per second
/// Positions are in subunits: a tile is 4 subunits and a tank moves 1 subunit per tick.
pub const SUB: i32 = 4;
/// Side of a tank in subunits: 3 tiles.
pub const SIZE: i32 = 3 * SUB;
const BULLET_SPEED: i32 = 3;
/// Free rows above and below the contributions, so a graph that is solid walls is still playable.
const MARGIN: i32 = 6;
const ENEMIES: usize = 3;
const WALL_COST: u32 = 2; // route cost of one hit point of wall
const RELOAD: u32 = 8; // ticks after a bullet ends before the next shot
const SAFE: i32 = 20; // subunits of free space a careful tank keeps from an enemy

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Dir {
    Up,
    Right,
    Down,
    Left,
}

impl Dir {
    const ALL: [Dir; 4] = [Dir::Up, Dir::Right, Dir::Down, Dir::Left];

    fn delta(self) -> (i32, i32) {
        match self {
            Dir::Up => (0, -1),
            Dir::Right => (1, 0),
            Dir::Down => (0, 1),
            Dir::Left => (-1, 0),
        }
    }

    fn horizontal(self) -> bool {
        matches!(self, Dir::Left | Dir::Right)
    }

    fn forward(self) -> bool {
        matches!(self, Dir::Right | Dir::Down)
    }
}

// What the renderer needs ------------------------------------------------------------------

pub struct Replay {
    pub w: i32, // arena size in tiles
    pub h: i32,
    pub walls: Vec<Wall>,
    pub tanks: Vec<Track>,
    pub shots: Vec<Shot>,
    pub deaths: Vec<Death>,
}

pub struct Wall {
    pub tile: (i32, i32),
    pub level: u8,
    /// (tick, level after the hit)
    pub hits: Vec<(u32, u8)>,
}

pub struct Track {
    pub player: bool,
    /// One frame per tick.
    pub frames: Vec<Frame>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: i32, // top left corner of the 3x3 tank, subunits
    pub y: i32,
    pub dir: Dir,
    pub alive: bool,
}

pub struct Shot {
    pub slot: usize,
    pub t0: u32,
    pub t1: u32,
    pub from: (i32, i32), // subunits
    pub to: (i32, i32),
}

pub struct Death {
    pub slot: usize,
    pub tick: u32,
    pub at: (i32, i32), // tank center, subunits
}

// Randomness ------------------------------------------------------------------------------

/// splitmix64: tiny and good enough for game decisions.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.next() % n as u64) as u32
    }

    fn range(&mut self, lo: u32, hi: u32) -> u32 {
        lo + self.below(hi - lo + 1)
    }

    fn chance(&mut self, per_mille: u32) -> bool {
        self.below(1000) < per_mille
    }
}

#[derive(PartialEq)]
enum Aim {
    No,
    /// An opponent is lined up and nothing is in the way.
    Clear,
    /// An opponent is lined up behind walls. Shooting them opens the way.
    Walled,
}

// The simulation --------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Traits {
    reaction: u32,   // ticks between seeing a target and shooting at it
    fire: u32,       // per mille chance per tick to shoot at an aimed target
    spray: u32,      // per mille chance per tick to shoot at nothing
    dodge: u32,      // per mille chance to sidestep an incoming bullet
    look: i32,       // how far ahead it notices an incoming bullet, subunits
    aggression: u32, // percent of the time it hunts instead of wandering
    tolerance: i32,  // how far off the lane it still considers a target aimed
    range: i32,      // longest shot it tries, subunits. A far shot keeps the gun busy for a long time
    standoff: i32,   // tiles it keeps from the opponent it hunts
    wary: i32,       // subunits: it leaves the line of an enemy lined up with it within this range, unless it can shoot first
}

struct Bullet {
    dir: Dir,
    lane: i32, // tile index across the flight direction
    a: i32,    // position along the flight direction, subunits
    shot: usize,
}

struct Tank {
    player: bool,
    x: i32,
    y: i32,
    dir: Dir,
    alive: bool,
    respawn_at: u32,
    to: Option<(i32, i32)>, // subunit position it is driving to
    bullet: Option<Bullet>,
    ready_at: u32,
    hold_until: u32,
    traits: Traits,
    path: VecDeque<Dir>,
    think_at: u32,
    stuck: u32,
    digging: bool,
    /// Set while on a mission to open a wall: the direction to face once in place.
    aim_at: Option<Dir>,
    seen: [Option<u32>; 4],
}

struct Sim {
    w: i32,
    h: i32,
    level: Vec<u8>,
    wall_ix: Vec<Option<usize>>,
    walls: Vec<Wall>,
    tanks: Vec<Tank>,
    shots: Vec<Shot>,
    deaths: Vec<Death>,
    rng: Rng,
}

fn point(b: &Bullet) -> (i32, i32) {
    if b.dir.horizontal() {
        (b.a, b.lane * SUB + 2)
    } else {
        (b.lane * SUB + 2, b.a)
    }
}

/// Where a bullet fired by `t` in direction `d` starts: its lane and the position along it.
/// The lane is the one through the center of the tank, which is where the barrel is.
fn muzzle(t: &Tank, d: Dir) -> (i32, i32) {
    let (cx, cy) = ((t.x + SIZE / 2).div_euclid(SUB), (t.y + SIZE / 2).div_euclid(SUB));
    match d {
        Dir::Right => (cy, t.x + SIZE),
        Dir::Left => (cy, t.x - 1),
        Dir::Down => (cx, t.y + SIZE),
        Dir::Up => (cx, t.y - 1),
    }
}

pub fn simulate(grid: &Grid, seed: u64) -> Replay {
    let mut sim = Sim::new(grid, seed);
    let mut frames: Vec<Vec<Frame>> = vec![Vec::new(); sim.tanks.len()];
    for t in 0..TICKS {
        for i in 0..sim.tanks.len() {
            sim.step_bullet(i, t);
        }
        sim.clash(t);
        for i in 0..sim.tanks.len() {
            sim.step_tank(i, t);
        }
        for (i, tank) in sim.tanks.iter().enumerate() {
            frames[i].push(Frame { x: tank.x, y: tank.y, dir: tank.dir, alive: tank.alive });
        }
    }
    Replay {
        w: sim.w,
        h: sim.h,
        walls: sim.walls,
        tanks: sim
            .tanks
            .iter()
            .zip(frames)
            .map(|(tank, frames)| Track { player: tank.player, frames })
            .collect(),
        shots: sim.shots,
        deaths: sim.deaths,
    }
}

impl Sim {
    fn new(grid: &Grid, seed: u64) -> Sim {
        let (w, h) = (grid.cols as i32 * 2 + 1, ROWS as i32 * 2 + 1 + MARGIN * 2);
        let mut sim = Sim {
            w,
            h,
            level: vec![0; (w * h) as usize],
            wall_ix: vec![None; (w * h) as usize],
            walls: Vec::new(),
            tanks: Vec::new(),
            shots: Vec::new(),
            deaths: Vec::new(),
            rng: Rng(seed),
        };
        for col in 0..grid.cols {
            for row in 0..ROWS {
                let level = grid.level(col, row);
                if level > 0 {
                    let tile = (col as i32 * 2 + 1, MARGIN + row as i32 * 2 + 1);
                    let ix = (tile.1 * w + tile.0) as usize;
                    sim.level[ix] = level;
                    sim.wall_ix[ix] = Some(sim.walls.len());
                    sim.walls.push(Wall { tile, level, hits: Vec::new() });
                }
            }
        }
        for slot in 0..=ENEMIES {
            let player = slot == 0;
            // The player is the sharpest: reacts fast, aims well, notices bullets early and
            // nearly always dodges them. The enemies are looser.
            let rng = &mut sim.rng;
            let traits = if player {
                Traits {
                    reaction: rng.range(3, 6),
                    fire: rng.range(450, 650),
                    spray: 0,
                    dodge: rng.range(900, 1000),
                    look: 128,
                    aggression: rng.range(75, 90),
                    tolerance: 0,
                    range: 200,
                    standoff: 10,
                    wary: 140,
                }
            } else {
                Traits {
                    reaction: rng.range(10, 30),
                    fire: rng.range(100, 300),
                    spray: rng.range(10, 30),
                    dodge: rng.range(100, 500),
                    look: 48,
                    aggression: rng.range(70, 95),
                    tolerance: rng.range(0, 3) as i32,
                    range: 200,
                    standoff: 4,
                    wary: 0,
                }
            };
            sim.tanks.push(Tank {
                player,
                x: 0,
                y: 0,
                dir: if player { Dir::Up } else { Dir::Down },
                alive: false,
                respawn_at: 0,
                to: None,
                bullet: None,
                ready_at: 5,
                hold_until: 0,
                traits,
                path: VecDeque::new(),
                think_at: 0,
                stuck: 0,
                digging: false,
                aim_at: None,
                seen: [None; 4],
            });
        }
        sim
    }

    fn level_at(&self, x: i32, y: i32) -> u8 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            0
        } else {
            self.level[(y * self.w + x) as usize]
        }
    }

    /// Hit points of the walls under a tank standing on tile (tx, ty).
    fn walls_under(&self, tx: i32, ty: i32) -> u32 {
        (0..3)
            .flat_map(|dy| (0..3).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| self.level_at(tx + dx, ty + dy) as u32)
            .sum()
    }

    fn can_stand(&self, tx: i32, ty: i32) -> bool {
        tx >= 0 && ty >= 0 && tx <= self.w - 3 && ty <= self.h - 3
    }

    fn blocked_by_tank(&self, me: usize, tx: i32, ty: i32) -> bool {
        let (rx, ry) = (tx * SUB, ty * SUB);
        let overlaps = |(ox, oy): (i32, i32)| (ox - rx).abs() < SIZE && (oy - ry).abs() < SIZE;
        self.tanks
            .iter()
            .enumerate()
            .any(|(j, o)| j != me && o.alive && (overlaps((o.x, o.y)) || o.to.map_or(false, overlaps)))
    }

    fn free_spot(&self, me: usize, tx: i32, ty: i32) -> bool {
        self.can_stand(tx, ty) && self.walls_under(tx, ty) == 0 && !self.blocked_by_tank(me, tx, ty)
    }

    // Bullets

    /// A bullet is gone: it hit something, met another bullet or left the image.
    fn end_bullet(&mut self, i: usize, t: u32, to: (i32, i32)) {
        if let Some(b) = self.tanks[i].bullet.take() {
            self.shots[b.shot].t1 = t;
            self.shots[b.shot].to = to;
            self.tanks[i].ready_at = t + RELOAD;
        }
    }

    fn step_bullet(&mut self, i: usize, t: u32) {
        let Some(b) = self.tanks[i].bullet.as_mut() else { return };
        let (dx, dy) = b.dir.delta();
        b.a += BULLET_SPEED * (dx + dy);
        let (dir, lane) = (b.dir, b.lane);
        let (px, py) = point(b);
        let (tx, ty) = (px.div_euclid(SUB), py.div_euclid(SUB));
        let edge = |tile: i32| if dir.forward() { tile * SUB } else { tile * SUB + SUB };
        let along = if dir.horizontal() { tx } else { ty };

        // Bullets fly on until they have left the arena and its one tile border, which is the edge of the image.
        let end = if tx < -1 || ty < -1 || tx > self.w || ty > self.h {
            Some((px.clamp(-SUB, (self.w + 1) * SUB), py.clamp(-SUB, (self.h + 1) * SUB)))
        } else if self.level_at(tx, ty) > 0 {
            let ix = (ty * self.w + tx) as usize;
            self.level[ix] -= 1;
            let wall = self.wall_ix[ix].expect("every wall tile has a wall");
            self.walls[wall].hits.push((t, self.level[ix]));
            Some(point(&Bullet { dir, lane, a: edge(along), shot: 0 }))
        } else if let Some(victim) = self.victim(i, px, py) {
            self.kill(victim, t);
            Some((px, py))
        } else {
            None
        };
        if let Some(to) = end {
            self.end_bullet(i, t, to);
        }
    }

    /// Bullets of opposing tanks that meet cancel each other.
    fn clash(&mut self, t: u32) {
        for i in 0..self.tanks.len() {
            for j in i + 1..self.tanks.len() {
                if self.tanks[i].player == self.tanks[j].player {
                    continue;
                }
                let (Some(a), Some(b)) = (&self.tanks[i].bullet, &self.tanks[j].bullet) else { continue };
                let (pa, pb) = (point(a), point(b));
                if (pa.0 - pb.0).abs() < SUB && (pa.1 - pb.1).abs() < SUB {
                    self.end_bullet(i, t, pa);
                    self.end_bullet(j, t, pb);
                }
            }
        }
    }

    fn victim(&self, shooter: usize, px: i32, py: i32) -> Option<usize> {
        let team = self.tanks[shooter].player;
        self.tanks.iter().position(|o| {
            o.alive && o.player != team && px >= o.x && px < o.x + SIZE && py >= o.y && py < o.y + SIZE
        })
    }

    fn kill(&mut self, j: usize, t: u32) {
        let delay = self.rng.range(50, 100);
        let tank = &mut self.tanks[j];
        tank.alive = false;
        tank.to = None;
        tank.respawn_at = t + delay;
        tank.path.clear();
        self.deaths.push(Death { slot: j, tick: t, at: (tank.x + SIZE / 2, tank.y + SIZE / 2) });
    }

    fn fire(&mut self, i: usize, t: u32) {
        let d = self.tanks[i].dir;
        let (lane, a) = muzzle(&self.tanks[i], d);
        let bullet = Bullet { dir: d, lane, a, shot: self.shots.len() };
        let from = point(&bullet);
        self.shots.push(Shot { slot: i, t0: t, t1: t, from, to: from });
        self.tanks[i].bullet = Some(bullet);
    }

    // Aiming

    /// No wall between two positions along a lane.
    fn lane_clear(&self, lane: i32, horizontal: bool, a: i32, b: i32) -> bool {
        let (lo, hi) = (a.min(b).div_euclid(SUB), a.max(b).div_euclid(SUB));
        (lo..=hi).all(|k| if horizontal { self.level_at(k, lane) } else { self.level_at(lane, k) } == 0)
    }

    /// Is an opponent lined up with tank `i` in direction `d`, as far as the tank can tell?
    fn aims(&self, i: usize, d: Dir) -> Aim {
        let me = &self.tanks[i];
        let (lane, a0) = muzzle(me, d);
        let centre = lane * SUB + 2;
        let tol = me.traits.tolerance;
        let lined_up = self.tanks.iter().filter_map(|o| {
            if !o.alive || o.player == me.player {
                return None;
            }
            let (across, along) = if d.horizontal() { (o.y, o.x) } else { (o.x, o.y) };
            if centre < across - tol || centre >= across + SIZE + tol {
                return None;
            }
            let (ahead, gap) = if d.forward() {
                (along + SIZE > a0, (along - a0).max(0))
            } else {
                (along <= a0, (a0 - (along + SIZE)).max(0))
            };
            if !ahead || gap > me.traits.range {
                return None;
            }
            let end = if d.forward() { a0 + gap } else { a0 - gap };
            Some(self.lane_clear(lane, d.horizontal(), a0, end))
        });
        lined_up.fold(Aim::No, |best, clear| match (best, clear) {
            (Aim::Clear, _) | (_, true) => Aim::Clear,
            _ => Aim::Walled,
        })
    }

    /// Direction and lane center of an enemy bullet about to hit a tank of team `player`
    /// standing with its corner at (x, y), if any. `look` is how far ahead it notices.
    fn threat(&self, player: bool, x: i32, y: i32, look: i32) -> Option<(Dir, i32)> {
        self.tanks.iter().find_map(|o| {
            let b = o.bullet.as_ref()?;
            if o.player == player {
                return None;
            }
            let centre = b.lane * SUB + 2;
            let (across, along) = if b.dir.horizontal() { (y, x) } else { (x, y) };
            if centre < across || centre >= across + SIZE {
                return None;
            }
            let gap = if b.dir.forward() { along - b.a } else { b.a - (along + SIZE) };
            // A bullet already beside the tank counts too: stepping into its lane now means a hit.
            (1 - SIZE..=look).contains(&gap).then_some((b.dir, centre))
        })
    }

    fn incoming(&self, i: usize) -> Option<(Dir, i32)> {
        let me = &self.tanks[i];
        self.threat(me.player, me.x, me.y, me.traits.look)
    }

    /// The distance to the nearest enemy lined up with a tank of team `player` standing with
    /// its corner at (x, y), with nothing in between and within `reach`.
    fn exposed_at(&self, player: bool, x: i32, y: i32, reach: i32) -> Option<i32> {
        self.tanks
            .iter()
            .filter(|o| o.alive && o.player != player)
            .flat_map(|o| {
                [true, false].into_iter().filter_map(move |horizontal| {
                    let (my_across, my_along, o_across, o_along) = if horizontal { (y, x, o.y, o.x) } else { (x, y, o.x, o.y) };
                    let lane = (o_across + SIZE / 2).div_euclid(SUB);
                    let centre = lane * SUB + 2;
                    let gap = (my_along - o_along).abs();
                    if centre < my_across || centre >= my_across + SIZE || gap > reach {
                        return None;
                    }
                    let (from, to) = if my_along > o_along { (o_along + SIZE, my_along) } else { (my_along + SIZE, o_along) };
                    self.lane_clear(lane, horizontal, from, to).then_some(gap)
                })
            })
            .min()
    }

    /// How bad it is for tank `i` to stand with its corner on tile (tx, ty). The lane of a bullet
    /// on its way counts most, and the nearer the lane is to the edge of the tank the better, so
    /// a dodge that takes two steps keeps going. Then comes being in the sights of an enemy it
    /// cannot shoot at right now, then crowding an enemy.
    fn danger(&self, i: usize, tx: i32, ty: i32, can_shoot: bool) -> i32 {
        let me = &self.tanks[i];
        let (x, y) = (tx * SUB, ty * SUB);
        let mut danger = 0;
        if let Some((dir, centre)) = self.threat(me.player, x, y, me.traits.look) {
            let across = if dir.horizontal() { y } else { x };
            danger += 500 + 40 * (centre - across).min(across + SIZE - centre);
        }
        match self.exposed_at(me.player, x, y, me.traits.wary) {
            Some(_) if can_shoot => danger += 10,
            Some(_) => danger += 300,
            None => {}
        }
        let crowded = self
            .tanks
            .iter()
            .any(|o| o.alive && o.player != me.player && (x - o.x).abs().max((y - o.y).abs()) - SIZE < SAFE);
        danger + if crowded { 100 } else { 0 }
    }

    /// The step a careful tank takes: staying (None) or any free neighbour, whichever is the
    /// safest, preferring the step along its path when it is as safe as the others.
    fn safe_move(&self, i: usize, toward: Option<Dir>, can_shoot: bool) -> Option<Dir> {
        let (tx, ty) = (self.tanks[i].x / SUB, self.tanks[i].y / SUB);
        let mut best = (self.danger(i, tx, ty, can_shoot) + 3, None);
        for d in Dir::ALL {
            let (dx, dy) = d.delta();
            if !self.free_spot(i, tx + dx, ty + dy) {
                continue;
            }
            let cost = self.danger(i, tx + dx, ty + dy, can_shoot) + if Some(d) == toward { 0 } else { 4 };
            if cost < best.0 {
                best = (cost, Some(d));
            }
        }
        best.1
    }

    // Tanks

    fn step_tank(&mut self, i: usize, t: u32) {
        if !self.tanks[i].alive {
            if t >= self.tanks[i].respawn_at && !self.spawn(i) {
                self.tanks[i].respawn_at = t + 1;
            }
            return;
        }
        if let Some((tx, ty)) = self.tanks[i].to {
            let tank = &mut self.tanks[i];
            tank.x += (tx - tank.x).signum();
            tank.y += (ty - tank.y).signum();
            if (tank.x, tank.y) == (tx, ty) {
                tank.to = None;
            }
        }
        self.maybe_fire(i, t);
        let tank = &self.tanks[i];
        if tank.to.is_none() && t >= tank.hold_until {
            self.decide(i, t);
        }
    }

    fn spawn(&mut self, i: usize) -> bool {
        let player = self.tanks[i].player;
        let mut best: Option<(i32, i32, i32)> = None;
        for _ in 0..12 {
            let tx = self.rng.below((self.w - 2) as u32) as i32;
            let rows = self.rng.below(MARGIN as u32 - 2) as i32;
            let ty = if player { self.h - 3 - rows } else { rows };
            if self.free_spot(i, tx, ty) {
                // Distance to the nearest opponent. Enemies take the first spot, the player the safest.
                let far = self
                    .tanks
                    .iter()
                    .filter(|o| o.alive && o.player != player)
                    .map(|o| (o.x - tx * SUB).abs() + (o.y - ty * SUB).abs())
                    .min()
                    .unwrap_or(i32::MAX);
                if !player {
                    best = Some((tx, ty, far));
                    break;
                }
                if best.map_or(true, |b| far > b.2) {
                    best = Some((tx, ty, far));
                }
            }
        }
        match best {
            Some((tx, ty, _)) => {
                let tank = &mut self.tanks[i];
                tank.alive = true;
                tank.x = tx * SUB;
                tank.y = ty * SUB;
                tank.dir = if player { Dir::Up } else { Dir::Down };
                tank.to = None;
                tank.path.clear();
                tank.think_at = 0;
                tank.digging = false;
                tank.aim_at = None;
                true
            }
            None => false,
        }
    }

    fn begin(&mut self, i: usize, d: Dir) {
        let tank = &mut self.tanks[i];
        let (dx, dy) = d.delta();
        tank.dir = d;
        tank.to = Some((tank.x + dx * SUB, tank.y + dy * SUB));
    }

    /// Shoots at what it aims at once its reaction time has passed, now and then at nothing,
    /// and at the wall in front of it while it is digging through.
    fn maybe_fire(&mut self, i: usize, t: u32) {
        let tank = &self.tanks[i];
        if tank.bullet.is_some() || t < tank.ready_at {
            return;
        }
        let (d, tr, digging) = (tank.dir, tank.traits, tank.digging);
        let mut shoot = false;
        match self.aims(i, d) {
            Aim::No => self.tanks[i].seen[d as usize] = None,
            aim => {
                let since = *self.tanks[i].seen[d as usize].get_or_insert(t);
                let chance = if aim == Aim::Clear { tr.fire } else { tr.fire / 3 };
                shoot = t - since >= tr.reaction && self.rng.chance(chance);
            }
        }
        if shoot || self.rng.chance(tr.spray) || (digging && self.rng.chance(250)) {
            self.fire(i, t);
        }
    }

    fn decide(&mut self, i: usize, t: u32) {
        let tr = self.tanks[i].traits;

        let can_shoot = self.tanks[i].bullet.is_none() && t >= self.tanks[i].ready_at;
        if tr.wary > 0 {
            // The player gets out of the way of what is coming and out of the sights it cannot answer.
            let (tx, ty) = (self.tanks[i].x / SUB, self.tanks[i].y / SUB);
            if self.danger(i, tx, ty, can_shoot) >= 300 {
                if let Some(d) = self.safe_move(i, None, can_shoot) {
                    self.tanks[i].path.clear();
                    self.begin(i, d);
                    return;
                }
            }
        } else if let Some((bullet_dir, centre)) = self.incoming(i) {
            if self.rng.chance(tr.dodge) {
                if let Some(d) = self.dodge_side(i, bullet_dir, centre) {
                    self.tanks[i].path.clear();
                    self.begin(i, d);
                    return;
                }
            }
        }

        // Turn towards an opponent that is lined up in another direction.
        if can_shoot {
            for d in Dir::ALL {
                let aim = self.aims(i, d);
                if aim == Aim::No {
                    self.tanks[i].seen[d as usize] = None;
                    continue;
                }
                let since = *self.tanks[i].seen[d as usize].get_or_insert(t);
                let chance = if aim == Aim::Clear { tr.fire * 4 } else { tr.fire * 4 / 3 };
                if t - since >= tr.reaction && self.rng.chance(chance.min(1000)) {
                    self.tanks[i].dir = d;
                    self.fire(i, t);
                    self.tanks[i].hold_until = t + 6;
                    return;
                }
            }
        }

        if t >= self.tanks[i].think_at {
            self.think(i, t);
        }
        let Some(&d) = self.tanks[i].path.front() else {
            if let Some(d) = self.tanks[i].aim_at {
                self.tanks[i].dir = d;
                self.tanks[i].digging = true;
            }
            return;
        };
        let (dx, dy) = d.delta();
        let (tx, ty) = (self.tanks[i].x / SUB + dx, self.tanks[i].y / SUB + dy);
        if !self.can_stand(tx, ty) {
            self.tanks[i].path.clear();
        } else if self.walls_under(tx, ty) > 0 {
            // Dig: face the wall and shoot. When that goes nowhere, shift sideways and try again.
            self.tanks[i].dir = d;
            self.tanks[i].digging = true;
            self.tanks[i].stuck += 1;
            if self.tanks[i].stuck > 40 {
                self.tanks[i].stuck = 0;
                if let Some(s) = self.side(i, d) {
                    self.tanks[i].path.clear();
                    self.begin(i, s);
                }
            }
        } else if self.blocked_by_tank(i, tx, ty) {
            self.tanks[i].stuck += 1;
            if self.tanks[i].stuck > 25 {
                self.tanks[i].stuck = 0;
                self.tanks[i].path.clear();
            }
        } else {
            if tr.wary > 0 {
                // Take the step only when it is the safest thing to do. After a while of waiting, go anyway.
                match self.safe_move(i, Some(d), can_shoot) {
                    Some(s) if s != d => {
                        self.tanks[i].path.clear();
                        self.begin(i, s);
                        return;
                    }
                    None if self.tanks[i].stuck < 40 => {
                        self.tanks[i].stuck += 1;
                        return;
                    }
                    _ => {}
                }
            }
            let tank = &mut self.tanks[i];
            tank.digging = false;
            tank.stuck = 0;
            tank.path.pop_front();
            if tank.path.is_empty() {
                let wait = if tank.aim_at.is_some() { (40, 80) } else { (5, 25) };
                tank.think_at = t + self.rng.range(wait.0, wait.1);
            }
            self.begin(i, d);
        }
    }

    /// A free neighbouring tile across the direction `d`, in random order.
    fn side(&mut self, i: usize, d: Dir) -> Option<Dir> {
        let mut options = if d.horizontal() { [Dir::Up, Dir::Down] } else { [Dir::Left, Dir::Right] };
        if self.rng.chance(500) {
            options.swap(0, 1);
        }
        self.first_free(i, options)
    }

    /// The step that gets the tank out of the lane of an incoming bullet: towards the nearer
    /// edge of the tank, and when the lane runs through its middle, the same way every time so
    /// it does not dither.
    fn dodge_side(&mut self, i: usize, bullet_dir: Dir, lane_centre: i32) -> Option<Dir> {
        let across = if bullet_dir.horizontal() { self.tanks[i].y } else { self.tanks[i].x };
        let column = (lane_centre - across).div_euclid(SUB);
        let options = match (bullet_dir.horizontal(), column <= 1) {
            (true, true) => [Dir::Down, Dir::Up],
            (true, false) => [Dir::Up, Dir::Down],
            (false, true) => [Dir::Right, Dir::Left],
            (false, false) => [Dir::Left, Dir::Right],
        };
        self.first_free(i, options)
    }

    fn first_free(&self, i: usize, options: [Dir; 2]) -> Option<Dir> {
        let (tx, ty) = (self.tanks[i].x / SUB, self.tanks[i].y / SUB);
        options.into_iter().find(|s| {
            let (dx, dy) = s.delta();
            self.free_spot(i, tx + dx, ty + dy)
        })
    }

    /// Picks what to do for the next stretch: hunt the nearest opponent, flank it, or wander.
    fn think(&mut self, i: usize, t: u32) {
        let tr = self.tanks[i].traits;
        let (mx, my) = (self.tanks[i].x, self.tanks[i].y);
        let mine = self.tanks[i].player;
        let nearest = self
            .tanks
            .iter()
            .filter(|o| o.alive && o.player != mine)
            .min_by_key(|o| (o.x - mx).abs() + (o.y - my).abs())
            .map(|o| (o.x.div_euclid(SUB), o.y.div_euclid(SUB)));

        self.tanks[i].aim_at = None;
        let mission = if self.rng.chance(350) { self.clearing_spot() } else { None };
        let (max_x, max_y) = (self.w - 3, self.h - 3);
        let goal = match nearest {
            _ if mission.is_some() => {
                let (spot, face) = mission.unwrap();
                self.tanks[i].aim_at = Some(face);
                spot
            }
            Some((ox, oy)) if self.rng.below(100) < tr.aggression => {
                if self.rng.chance(300) {
                    let far = self.rng.range(8, 24) as i32;
                    let sign = if self.rng.chance(500) { 1 } else { -1 };
                    if self.rng.chance(500) {
                        (ox, (oy + sign * far.min(12)).clamp(0, max_y), 0)
                    } else {
                        ((ox + sign * far).clamp(0, max_x), oy, 0)
                    }
                } else {
                    (ox, oy, tr.standoff)
                }
            }
            _ => {
                let mut spot = (self.rng.below((self.w - 2) as u32) as i32, self.rng.below((self.h - 2) as u32) as i32);
                for _ in 0..8 {
                    if self.walls_under(spot.0, spot.1) == 0 {
                        break;
                    }
                    spot = (self.rng.below((self.w - 2) as u32) as i32, self.rng.below((self.h - 2) as u32) as i32);
                }
                (spot.0, spot.1, 1)
            }
        };
        let start = (mx.div_euclid(SUB), my.div_euclid(SUB));
        self.tanks[i].path = self.route(start, goal);
        self.tanks[i].think_at = t + self.rng.range(40, 120);
    }

    /// A place to stand and a direction to face to shoot a random wall, to open space.
    fn clearing_spot(&mut self) -> Option<((i32, i32, i32), Dir)> {
        for _ in 0..6 {
            let (wx, wy) = self.walls.get(self.rng.below(self.walls.len().max(1) as u32) as usize)?.tile;
            if self.level_at(wx, wy) == 0 {
                continue;
            }
            let face = Dir::ALL[self.rng.below(4) as usize];
            let k = self.rng.range(0, 3) as i32;
            // The center tile of the tank must be in the lane of the wall.
            let (sx, sy) = match face {
                Dir::Right => (wx - 3 - k, wy - 1),
                Dir::Left => (wx + 1 + k, wy - 1),
                Dir::Down => (wx - 1, wy - 3 - k),
                Dir::Up => (wx - 1, wy + 1 + k),
            };
            if self.can_stand(sx, sy) && self.walls_under(sx, sy) == 0 {
                return Some(((sx, sy, 0), face));
            }
        }
        None
    }

    /// Cheapest way to a tile within `radius` of the goal. Walls are crossed, at the price of
    /// the bullets they take, so a tank can dig through a solid block of contributions.
    fn route(&self, start: (i32, i32), (gx, gy, radius): (i32, i32, i32)) -> VecDeque<Dir> {
        let (nw, nh) = (self.w - 2, self.h - 2);
        let ix = |x: i32, y: i32| (y * nw + x) as usize;
        let mut dist = vec![u32::MAX; (nw * nh) as usize];
        let mut came: Vec<Option<Dir>> = vec![None; dist.len()];
        let mut heap = BinaryHeap::new();
        dist[ix(start.0, start.1)] = 0;
        heap.push(Reverse((0u32, start.0, start.1)));
        while let Some(Reverse((d, x, y))) = heap.pop() {
            if d > dist[ix(x, y)] {
                continue;
            }
            if (x - gx).abs().max((y - gy).abs()) <= radius {
                let mut path = VecDeque::new();
                let (mut cx, mut cy) = (x, y);
                while let Some(dir) = came[ix(cx, cy)] {
                    path.push_front(dir);
                    let (dx, dy) = dir.delta();
                    (cx, cy) = (cx - dx, cy - dy);
                }
                return path;
            }
            for dir in Dir::ALL {
                let (dx, dy) = dir.delta();
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= nw || ny >= nh {
                    continue;
                }
                let next = d + 1 + WALL_COST * self.walls_under(nx, ny);
                if next < dist[ix(nx, ny)] {
                    dist[ix(nx, ny)] = next;
                    came[ix(nx, ny)] = Some(dir);
                    heap.push(Reverse((next, nx, ny)));
                }
            }
        }
        VecDeque::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(text: &str) -> Grid {
        Grid::from_text(text)
    }

    fn filled(cell: &str) -> Grid {
        let row = cell.repeat(53);
        map(&[row.as_str(); ROWS].join("\n"))
    }

    fn empty() -> Grid {
        filled(".")
    }

    /// Every day filled in at the highest level: a solid block of walls.
    fn solid() -> Grid {
        filled("4")
    }

    const SPARSE: &str = "..21...\n.1.4.2.\n.......\n3..1..3\n.......\n2.4.1.2\n.......";

    /// The sparse pattern repeated to the width of a real year.
    fn year() -> Grid {
        let rows: Vec<String> = SPARSE.lines().map(|l| l.repeat(8)[..53].to_string()).collect();
        map(&rows.join("\n"))
    }

    fn rects_overlap(a: &Frame, b: &Frame) -> bool {
        (a.x - b.x).abs() < SIZE && (a.y - b.y).abs() < SIZE
    }

    /// Checks what any finished match must satisfy.
    fn check(grid: &Grid, seed: u64) -> Replay {
        let replay = simulate(grid, seed);
        // When each wall tile stops being a wall.
        let gone = |tx: i32, ty: i32| -> u32 {
            replay.walls.iter().find(|w| w.tile == (tx, ty)).map_or(0, |w| {
                w.hits.iter().find(|&&(_, l)| l == 0).map_or(u32::MAX, |&(t, _)| t)
            })
        };
        for t in 0..TICKS as usize {
            for (n, track) in replay.tanks.iter().enumerate() {
                let f = &track.frames[t];
                if !f.alive {
                    continue;
                }
                assert!(f.x >= 0 && f.y >= 0 && f.x + SIZE <= replay.w * SUB && f.y + SIZE <= replay.h * SUB, "tank left the arena");
                for tx in f.x.div_euclid(SUB)..=(f.x + SIZE - 1).div_euclid(SUB) {
                    for ty in f.y.div_euclid(SUB)..=(f.y + SIZE - 1).div_euclid(SUB) {
                        assert!(t as u32 >= gone(tx, ty), "tank {n} inside a wall at tick {t}");
                    }
                }
                for other in &replay.tanks[n + 1..] {
                    let g = &other.frames[t];
                    assert!(!g.alive || !rects_overlap(f, g), "tanks overlap at tick {t}");
                }
            }
        }
        for shot in &replay.shots {
            assert!(shot.t1 >= shot.t0);
        }
        replay
    }

    fn deaths_of(replay: &Replay, player: bool) -> usize {
        replay.deaths.iter().filter(|d| (d.slot == 0) == player).count()
    }

    #[test]
    fn same_seed_same_match() {
        let grid = map(SPARSE);
        let (a, b) = (simulate(&grid, 9), simulate(&grid, 9));
        assert_eq!(a.shots.len(), b.shots.len());
        assert!(a.tanks[1].frames == b.tanks[1].frames);
    }

    #[test]
    fn battle_happens_on_an_empty_graph() {
        let mut kills = 0;
        for seed in 0..6 {
            let replay = check(&empty(), seed);
            assert!(!replay.shots.is_empty());
            kills += replay.deaths.len();
        }
        assert!(kills > 0, "nobody ever got hit");
    }

    #[test]
    fn walls_get_shot_and_dense_graphs_stay_playable() {
        let mut hits = 0;
        for seed in 0..4 {
            let replay = check(&solid(), seed);
            hits += replay.walls.iter().map(|w| w.hits.len()).sum::<usize>();
            let moved = replay.tanks.iter().any(|t| t.frames.windows(2).any(|w| w[0].x != w[1].x || w[0].y != w[1].y));
            assert!(moved);
        }
        assert!(hits > 0, "no wall was ever hit");
    }

    #[test]
    fn odd_shapes_run() {
        for text in [".\n.\n.\n.\n.\n.\n.", "4\n4\n4\n4\n4\n4\n4", "4444444444\n..........\n..........\n..........\n..........\n..........\n.........."] {
            check(&map(text), 3);
        }
    }

    #[test]
    fn the_player_survives_better_than_the_enemies() {
        let (mut player, mut enemies) = (0, 0);
        for seed in 0..12 {
            for grid in [empty(), solid(), year()] {
                let replay = simulate(&grid, seed);
                player += deaths_of(&replay, true);
                enemies += deaths_of(&replay, false);
            }
        }
        assert!(player * 2 <= enemies, "player died {player} times, enemies {enemies}");
    }

    /// Places a tank by hand, for the bullet tests.
    fn place(sim: &mut Sim, i: usize, tx: i32, ty: i32, dir: Dir) {
        let tank = &mut sim.tanks[i];
        tank.alive = true;
        tank.x = tx * SUB;
        tank.y = ty * SUB;
        tank.dir = dir;
        tank.ready_at = 0;
    }

    #[test]
    fn bullets_leave_the_barrel_and_fly_to_the_edge_of_the_image() {
        let mut sim = Sim::new(&empty(), 1);
        place(&mut sim, 0, 10, 2, Dir::Right);
        sim.fire(0, 0);
        // The tank covers tiles 10 to 12, its barrel is on the lane of tile row 3.
        assert_eq!(sim.shots[0].from, (10 * SUB + SIZE, 3 * SUB + 2));
        for t in 1..400 {
            sim.step_bullet(0, t);
        }
        assert!(sim.tanks[0].bullet.is_none());
        assert_eq!(sim.shots[0].to.0, (sim.w + 1) * SUB, "bullet stopped before the edge");
    }

    #[test]
    fn bullets_that_meet_cancel_each_other() {
        let mut sim = Sim::new(&empty(), 1);
        place(&mut sim, 0, 5, 3, Dir::Right);
        place(&mut sim, 1, 40, 3, Dir::Left);
        sim.fire(0, 0);
        sim.fire(1, 0);
        let mut met = false;
        for t in 1..200 {
            sim.step_bullet(0, t);
            sim.step_bullet(1, t);
            sim.clash(t);
            if sim.tanks[0].bullet.is_none() {
                met = true;
                break;
            }
        }
        assert!(met, "the bullets flew through each other");
        assert!(sim.tanks[1].bullet.is_none() && sim.deaths.is_empty());
        // They end where they meet, between the two tanks.
        let (a, b) = (&sim.shots[0], &sim.shots[1]);
        assert!(a.to.0 > a.from.0 && b.to.0 < b.from.0 && (a.to.0 - b.to.0).abs() < SUB);
    }
}
