//! The match: one player tank against enemy tanks on a tile lattice, simulated tick by tick.
//!
//! Every contribution is a wall tile with a free lane tile between neighbours. Tanks are 3x3
//! tiles, so the center of a tank is the center of a tile and its bullets fly along the lane
//! of that tile, straight out of the barrel. Tanks drive one tile at a time, bullets hit the
//! first wall or tank in the lane and cancel other bullets they meet. Tanks decide with a
//! small amount of strategy and a lot of imperfection, so shots miss, walls get opened and
//! the match differs from seed to seed. The yellow player tank is the sharpest of them.
//!
//! The rules follow the original game. Enemies come from a reserve of 20, three at a time, in
//! four kinds (basic, fast, power, armor). Every fourth or so flashes, and shooting it drops a
//! star. The star upgrades the player in three steps: faster bullets, two bullets at a time,
//! bullets that take two hit points off a wall. The match ends when every wall is gone and
//! the reserve is spent.

use crate::grid::{Grid, ROWS};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, VecDeque};

/// A match ends on its own once the walls are gone and the reserve is spent. This is the cap
/// for the graphs that take longer: 5 minutes at 20 ticks per second.
pub const MAX_TICKS: u32 = 6000;
/// Ticks of quiet after the last wall or enemy is gone, before the loop starts over.
const TAIL: u32 = 40;
/// Positions are in subunits: a tile is 4 subunits and a tank moves 1 subunit per tick.
pub const SUB: i32 = 4;
/// Side of a tank in subunits: 3 tiles.
pub const SIZE: i32 = 3 * SUB;
/// Bullets move one subunit at a time, up to this many per tick.
const BULLET_STEPS: i32 = 6;
/// Tank speeds are in eighths of a subunit per tick.
const SPEED_UNIT: i32 = 8;
const RESERVE: usize = 20;
/// The enemies that carry a star, counting from 0 like the original (the 4th, 11th and 18th).
const CARRIERS: [usize; 3] = [3, 10, 17];
/// Free rows above and below the contributions, so a graph that is solid walls is still playable.
const MARGIN: i32 = 6;
const ENEMIES: usize = 3;
const WALL_COST: u32 = 2; // route cost of one hit point of wall
const PLAYER_WALL_COST: u32 = 12; // the player goes around when it can
const CLOSE: i32 = 28; // subunits: a target this near cannot step out of the way
const HUNT_RANGE: i32 = 120; // subunits: the player goes after enemies this near
const SPAWN_REACH: i32 = 30; // tiles either side of the player where enemies come in
const HUNT_TILES: i32 = 14; // how far around itself the player looks for a spot to shoot from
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

    fn opposite(self) -> Dir {
        match self {
            Dir::Up => Dir::Down,
            Dir::Right => Dir::Left,
            Dir::Down => Dir::Up,
            Dir::Left => Dir::Right,
        }
    }
}

/// The kinds of enemy tank in the original game.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Kind {
    Basic,
    Fast,
    Power,
    Armor,
}

/// What a tank is good at. Speed is in eighths of a subunit per tick, bullet speed in subunits.
#[derive(Clone, Copy)]
struct Spec {
    speed: i32,
    bullet: i32,
    power: u8, // hit points a bullet takes off a wall
    hp: u8,
    reload: u32, // ticks between two shots
    limit: usize, // bullets in flight at once
}

/// The numbers keep the ratios of the original: fast tanks drive twice as fast as basic ones,
/// power tanks shoot twice as fast and break more, armor tanks take four hits.
fn enemy_spec(kind: Kind) -> Spec {
    let base = Spec { speed: 8, bullet: 3, power: 1, hp: 1, reload: 6, limit: 1 };
    match kind {
        Kind::Basic => base,
        Kind::Fast => Spec { speed: 14, bullet: 4, reload: 4, ..base },
        Kind::Power => Spec { bullet: 6, power: 2, reload: 4, ..base },
        Kind::Armor => Spec { bullet: 4, hp: 4, reload: 4, ..base },
    }
}

/// The star: level 1 shoots faster, 2 carries two bullets, 3 breaks two hit points of wall.
fn player_spec(level: u8) -> Spec {
    Spec {
        speed: 11,
        bullet: if level == 0 { 3 } else { 4 },
        power: if level == 3 { 2 } else { 1 },
        hp: 1,
        reload: if level == 0 { 6 } else { 4 },
        limit: if level >= 2 { 2 } else { 1 },
    }
}

// What the renderer needs ------------------------------------------------------------------

pub struct Replay {
    pub w: i32, // arena size in tiles
    pub h: i32,
    pub ticks: u32,
    pub walls: Vec<Wall>,
    pub tanks: Vec<Track>,
    pub shots: Vec<Shot>,
    pub deaths: Vec<Death>,
    pub items: Vec<Item>,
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
    /// (tick, look) whenever the tank changes how it looks.
    pub looks: Vec<(u32, Look)>,
}

/// How a tank is drawn: for the player the star level, for an enemy its kind.
#[derive(Clone, Copy, PartialEq)]
pub struct Look {
    pub sprite: u8,
    /// Flashing: shooting it drops a star.
    pub flash: bool,
    pub hp: u8,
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
    /// Which of the tank's bullet elements this one uses: 0 or 1.
    pub chan: usize,
    pub t0: u32,
    pub t1: u32,
    pub from: (i32, i32), // subunits
    pub to: (i32, i32),
}

/// A star lying on the field.
pub struct Item {
    pub t0: u32,
    pub t1: u32,
    pub at: (i32, i32), // subunits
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
    dig: u32,        // per mille chance per tick to shoot at the wall it is clearing
    lead: bool,      // aims at where the target will be, shoots bullets down, plans where to stand
}

struct Bullet {
    dir: Dir,
    lane: i32, // tile index across the flight direction
    a: i32,    // position along the flight direction, subunits
    shot: usize,
    chan: usize,
    speed: i32,
    power: u8,
}

struct Tank {
    player: bool,
    x: i32,
    y: i32,
    dir: Dir,
    alive: bool,
    respawn_at: u32,
    to: Option<(i32, i32)>, // subunit position it is driving to
    acc: i32,               // eighths of a subunit not driven yet
    bullets: Vec<Bullet>,
    spec: Spec,
    kind: Kind,
    carrier: bool,
    hp: u8,
    level: u8, // the player's star level
    ready_at: u32,
    hold_until: u32,
    traits: Traits,
    path: VecDeque<Dir>,
    think_at: u32,
    stuck: u32,
    digging: bool,
    /// On a mission to open walls, as opposed to one to meet an enemy.
    clearing: bool,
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
    items: Vec<Item>,
    /// The star on the field, if any: an index into `items`.
    item: Option<usize>,
    /// The enemies still to come, the next one last.
    reserve: Vec<(Kind, bool)>,
    looks: Vec<Vec<(u32, Look)>>,
    walls_left: usize,
    rng: Rng,
}

/// A contribution is one hit point for the two palest levels and two for the two darkest.
/// What is left of a wall is drawn with the level that has as many hit points.
fn shade(level: u8, hp: u8) -> u8 {
    match hp {
        0 => 0,
        h if h >= level.div_ceil(2) => level,
        _ => level - 2,
    }
}

fn point(b: &Bullet) -> (i32, i32) {
    if b.dir.horizontal() {
        (b.a, b.lane * SUB + 2)
    } else {
        (b.lane * SUB + 2, b.a)
    }
}

/// Where tank `o` will be when a bullet of the given speed has covered `gap` subunits, if it
/// keeps driving where it is going.
fn ahead(o: &Tank, gap: i32, speed: i32) -> (i32, i32) {
    let Some((tx, ty)) = o.to else { return (o.x, o.y) };
    let reach = o.spec.speed * (gap / speed) / SPEED_UNIT;
    (o.x + (tx - o.x).clamp(-reach, reach), o.y + (ty - o.y).clamp(-reach, reach))
}

/// Where a bullet fired by `t` in direction `d` starts: its lane and the position along it.
/// The lane is the one through the center of the tank, which is where the barrel is.
fn muzzle(t: &Tank, d: Dir) -> (i32, i32) {
    muzzle_at(t.x, t.y, d)
}

fn muzzle_at(x: i32, y: i32, d: Dir) -> (i32, i32) {
    let (cx, cy) = ((x + SIZE / 2).div_euclid(SUB), (y + SIZE / 2).div_euclid(SUB));
    match d {
        Dir::Right => (cy, x + SIZE),
        Dir::Left => (cy, x - 1),
        Dir::Down => (cx, y + SIZE),
        Dir::Up => (cx, y - 1),
    }
}

pub fn simulate(grid: &Grid, seed: u64) -> Replay {
    let mut sim = Sim::new(grid, seed);
    let mut frames: Vec<Vec<Frame>> = vec![Vec::new(); sim.tanks.len()];
    let mut finish = None;
    for t in 0..MAX_TICKS {
        sim.bullets(t);
        for i in 0..sim.tanks.len() {
            sim.step_tank(i, t);
        }
        sim.pick_up(t);
        for (i, tank) in sim.tanks.iter().enumerate() {
            frames[i].push(Frame { x: tank.x, y: tank.y, dir: tank.dir, alive: tank.alive });
        }
        if finish.is_none() && sim.done() {
            finish = Some(t + TAIL);
        }
        if finish == Some(t) {
            break;
        }
    }
    let ticks = frames[0].len() as u32;
    // Bullets still flying and a star still lying there when the loop ends.
    for tank in &sim.tanks {
        for b in &tank.bullets {
            sim.shots[b.shot].t1 = ticks;
        }
    }
    if let Some(n) = sim.item {
        sim.items[n].t1 = ticks;
    }
    Replay {
        w: sim.w,
        h: sim.h,
        ticks,
        walls: sim.walls,
        tanks: sim
            .tanks
            .iter()
            .zip(frames)
            .zip(sim.looks)
            .map(|((tank, frames), looks)| Track { player: tank.player, frames, looks })
            .collect(),
        shots: sim.shots,
        deaths: sim.deaths,
        items: sim.items,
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
            items: Vec::new(),
            item: None,
            reserve: Vec::new(),
            looks: vec![Vec::new(); ENEMIES + 1],
            walls_left: 0,
            rng: Rng(seed),
        };
        for col in 0..grid.cols {
            for row in 0..ROWS {
                let level = grid.level(col, row);
                if level > 0 {
                    let tile = (col as i32 * 2 + 1, MARGIN + row as i32 * 2 + 1);
                    let ix = (tile.1 * w + tile.0) as usize;
                    sim.level[ix] = level.div_ceil(2);
                    sim.wall_ix[ix] = Some(sim.walls.len());
                    sim.walls.push(Wall { tile, level, hits: Vec::new() });
                }
            }
        }
        sim.walls_left = sim.walls.len();
        for n in 0..RESERVE {
            let kind = match sim.rng.below(100) {
                0..=39 => Kind::Basic,
                40..=64 => Kind::Fast,
                65..=84 => Kind::Power,
                _ => Kind::Armor,
            };
            sim.reserve.push((kind, CARRIERS.contains(&n)));
        }
        sim.reserve.reverse();
        for slot in 0..=ENEMIES {
            let player = slot == 0;
            let traits = sim.traits(player);
            sim.tanks.push(Tank {
                player,
                x: 0,
                y: 0,
                dir: if player { Dir::Up } else { Dir::Down },
                alive: false,
                respawn_at: 0,
                to: None,
                acc: 0,
                bullets: Vec::new(),
                spec: player_spec(0),
                kind: Kind::Basic,
                carrier: false,
                hp: 1,
                level: 0,
                ready_at: 5,
                hold_until: 0,
                traits,
                path: VecDeque::new(),
                think_at: 0,
                stuck: 0,
                digging: false,
                clearing: false,
                aim_at: None,
                seen: [None; 4],
            });
        }
        sim
    }

    /// The player is the sharpest: reacts fast, aims well, leads its shots, notices bullets
    /// early and nearly always dodges them. The enemies are looser.
    fn traits(&mut self, player: bool) -> Traits {
        let rng = &mut self.rng;
        if player {
            Traits {
                reaction: rng.range(1, 2),
                fire: rng.range(800, 1000),
                spray: 0,
                dodge: rng.range(900, 1000),
                look: 128,
                aggression: rng.range(85, 95),
                tolerance: -3,
                range: 64,
                standoff: 10,
                wary: 140,
                dig: 1000,
                lead: true,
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
                dig: 250,
                lead: false,
            }
        }
    }

    /// Everything is over: no walls, no enemies on the field and none left to come.
    fn done(&self) -> bool {
        self.walls_left == 0 && self.reserve.is_empty() && self.tanks.iter().all(|t| t.player || !t.alive)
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

    /// Moves every bullet, one subunit at a time so nothing is skipped, and cancels the ones that meet.
    fn bullets(&mut self, t: u32) {
        for step in 0..BULLET_STEPS {
            for i in 0..self.tanks.len() {
                let mut k = 0;
                while k < self.tanks[i].bullets.len() {
                    if step < self.tanks[i].bullets[k].speed && self.step_bullet(i, k, t) {
                        continue;
                    }
                    k += 1;
                }
            }
            self.clash(t);
        }
    }

    /// A bullet is gone: it hit something, met another bullet or left the image.
    fn end_bullet(&mut self, i: usize, k: usize, t: u32, to: (i32, i32)) {
        let b = self.tanks[i].bullets.remove(k);
        self.shots[b.shot].t1 = t;
        self.shots[b.shot].to = to;
    }

    /// Moves bullet `k` of tank `i` by one subunit. True when it ended.
    fn step_bullet(&mut self, i: usize, k: usize, t: u32) -> bool {
        let b = &mut self.tanks[i].bullets[k];
        let (dx, dy) = b.dir.delta();
        b.a += dx + dy;
        let (dir, lane, power) = (b.dir, b.lane, b.power);
        let (px, py) = point(b);
        let (tx, ty) = (px.div_euclid(SUB), py.div_euclid(SUB));
        let edge = |tile: i32| if dir.forward() { tile * SUB } else { tile * SUB + SUB };
        let along = if dir.horizontal() { tx } else { ty };

        // Bullets fly on until they have left the arena and its one tile border, which is the edge of the image.
        let end = if tx < -1 || ty < -1 || tx > self.w || ty > self.h {
            Some((px.clamp(-SUB, (self.w + 1) * SUB), py.clamp(-SUB, (self.h + 1) * SUB)))
        } else if self.level_at(tx, ty) > 0 {
            let ix = (ty * self.w + tx) as usize;
            self.level[ix] -= power.min(self.level[ix]);
            if self.level[ix] == 0 {
                self.walls_left -= 1;
            }
            let wall = self.wall_ix[ix].expect("every wall tile has a wall");
            let shown = shade(self.walls[wall].level, self.level[ix]);
            self.walls[wall].hits.push((t, shown));
            Some(point(&Bullet { dir, lane, a: edge(along), shot: 0, chan: 0, speed: 0, power: 0 }))
        } else if let Some(victim) = self.victim(i, px, py) {
            self.hit(victim, t);
            Some((px, py))
        } else {
            None
        };
        match end {
            Some(to) => {
                self.end_bullet(i, k, t, to);
                true
            }
            None => false,
        }
    }

    /// Bullets of opposing tanks that meet cancel each other.
    fn clash(&mut self, t: u32) {
        let mut gone = Vec::new();
        for i in 0..self.tanks.len() {
            for j in i + 1..self.tanks.len() {
                if self.tanks[i].player == self.tanks[j].player {
                    continue;
                }
                for (a, b) in self.tanks[i].bullets.iter().flat_map(|a| self.tanks[j].bullets.iter().map(move |b| (a, b))) {
                    let (pa, pb) = (point(a), point(b));
                    if (pa.0 - pb.0).abs() < SUB && (pa.1 - pb.1).abs() < SUB {
                        gone.push((i, a.shot, pa));
                        gone.push((j, b.shot, pb));
                    }
                }
            }
        }
        for (i, shot, at) in gone {
            if let Some(k) = self.tanks[i].bullets.iter().position(|b| b.shot == shot) {
                self.end_bullet(i, k, t, at);
            }
        }
    }

    fn victim(&self, shooter: usize, px: i32, py: i32) -> Option<usize> {
        let team = self.tanks[shooter].player;
        self.tanks.iter().position(|o| {
            o.alive && o.player != team && px >= o.x && px < o.x + SIZE && py >= o.y && py < o.y + SIZE
        })
    }

    /// A bullet found tank `j`. A flashing tank loses its star to the field, an armored one
    /// takes four hits, the rest go down at once.
    fn hit(&mut self, j: usize, t: u32) {
        if self.tanks[j].carrier {
            self.tanks[j].carrier = false;
            self.drop_star(t);
        }
        if self.tanks[j].hp > 1 {
            self.tanks[j].hp -= 1;
            self.note_look(j, t);
        } else {
            self.kill(j, t);
        }
    }

    fn kill(&mut self, j: usize, t: u32) {
        let delay = self.rng.range(50, 100);
        let tank = &mut self.tanks[j];
        tank.alive = false;
        tank.to = None;
        tank.respawn_at = t + delay;
        tank.path.clear();
        if tank.player {
            // Like the original, a lost tank loses its stars.
            tank.level = 0;
        }
        self.deaths.push(Death { slot: j, tick: t, at: (tank.x + SIZE / 2, tank.y + SIZE / 2) });
    }

    fn can_shoot(&self, i: usize, t: u32) -> bool {
        let tank = &self.tanks[i];
        tank.bullets.len() < tank.spec.limit && t >= tank.ready_at
    }

    fn fire(&mut self, i: usize, t: u32) {
        let tank = &self.tanks[i];
        let (lane, a) = muzzle(tank, tank.dir);
        let chan = if tank.bullets.iter().any(|b| b.chan == 0) { 1 } else { 0 };
        let bullet = Bullet { dir: tank.dir, lane, a, shot: self.shots.len(), chan, speed: tank.spec.bullet, power: tank.spec.power };
        let from = point(&bullet);
        self.shots.push(Shot { slot: i, chan, t0: t, t1: t, from, to: from });
        let tank = &mut self.tanks[i];
        tank.bullets.push(bullet);
        tank.ready_at = t + tank.spec.reload;
    }

    // The star

    fn drop_star(&mut self, t: u32) {
        for _ in 0..30 {
            let (tx, ty) = (self.rng.below((self.w - 2) as u32) as i32, self.rng.below((self.h - 2) as u32) as i32);
            if self.can_stand(tx, ty) && self.walls_under(tx, ty) == 0 {
                if let Some(n) = self.item {
                    self.items[n].t1 = t;
                }
                // The tile the star lies on is the center of a tank standing at (tx, ty).
                self.items.push(Item { t0: t, t1: t, at: ((tx + 1) * SUB + 2, (ty + 1) * SUB + 2) });
                self.item = Some(self.items.len() - 1);
                return;
            }
        }
    }

    /// The player drives over the star: one level up, at most three.
    fn pick_up(&mut self, t: u32) {
        let Some(n) = self.item else { return };
        let (ix, iy) = self.items[n].at;
        let p = &mut self.tanks[0];
        if !p.alive || ix < p.x || ix >= p.x + SIZE || iy < p.y || iy >= p.y + SIZE {
            return;
        }
        self.items[n].t1 = t;
        self.item = None;
        p.level = (p.level + 1).min(3);
        p.spec = player_spec(p.level);
        self.note_look(0, t);
    }

    fn note_look(&mut self, i: usize, t: u32) {
        let tank = &self.tanks[i];
        let look = Look { sprite: if tank.player { tank.level } else { tank.kind as u8 }, flash: tank.carrier, hp: tank.hp };
        if self.looks[i].last().is_none_or(|&(_, last)| last != look) {
            self.looks[i].push((t, look));
        }
    }

    // Aiming

    /// No wall between two positions along a lane.
    fn lane_clear(&self, lane: i32, horizontal: bool, a: i32, b: i32) -> bool {
        let (lo, hi) = (a.min(b).div_euclid(SUB), a.max(b).div_euclid(SUB));
        (lo..=hi).all(|k| if horizontal { self.level_at(k, lane) } else { self.level_at(lane, k) } == 0)
    }

    /// Is an opponent lined up with tank `i` in direction `d`, as far as the tank can tell?
    fn aims(&self, i: usize, d: Dir) -> Aim {
        self.aims_from(i, self.tanks[i].x, self.tanks[i].y, d)
    }

    /// The same, for tank `i` standing with its corner at (x, y).
    fn aims_from(&self, i: usize, x: i32, y: i32, d: Dir) -> Aim {
        let me = &self.tanks[i];
        let (lane, a0) = muzzle_at(x, y, d);
        let centre = lane * SUB + 2;
        let tol = me.traits.tolerance;
        let lined_up = self.tanks.iter().filter_map(|o| {
            if !o.alive || o.player == me.player {
                return None;
            }
            let (ox, oy) = if me.traits.lead {
                ahead(o, ((if d.horizontal() { o.x } else { o.y }) - a0).abs(), me.spec.bullet)
            } else {
                (o.x, o.y)
            };
            let (across, along) = if d.horizontal() { (oy, ox) } else { (ox, oy) };
            let (ahead, gap) = if d.forward() {
                (along + SIZE > a0, (along - a0).max(0))
            } else {
                (along <= a0, (a0 - (along + SIZE)).max(0))
            };
            // The player shoots at a distance only when the bullet would hit dead center, so that
            // a step aside does not save the target. Close up, any hit will do.
            let tol = if me.traits.lead && gap <= CLOSE { 0 } else { tol };
            if centre < across - tol || centre >= across + SIZE + tol || !ahead || gap > me.traits.range {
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
        self.tanks.iter().filter(|o| o.player != player).flat_map(|o| o.bullets.iter()).find_map(|b| {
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

    /// An enemy bullet flying down the lane of my barrel straight at me: the direction to face
    /// to shoot it down, if there is time. Two bullets that meet cancel each other.
    fn intercept(&self, i: usize) -> Option<Dir> {
        let me = &self.tanks[i];
        let (cx, cy) = ((me.x + SIZE / 2).div_euclid(SUB), (me.y + SIZE / 2).div_euclid(SUB));
        self.tanks.iter().filter(|o| o.player != me.player).flat_map(|o| o.bullets.iter()).find_map(|b| {
            if b.lane != if b.dir.horizontal() { cy } else { cx } {
                return None;
            }
            let face = b.dir.opposite();
            let (lane, a0) = muzzle(me, face);
            let gap = if b.dir.forward() { a0 - b.a } else { b.a - a0 };
            (6..=me.traits.look).contains(&gap).then_some(())?;
            self.lane_clear(lane, face.horizontal(), b.a, a0).then_some(face)
        })
    }

    /// Is there a wall in the lane of the barrel, within reach?
    fn walls_ahead(&self, i: usize) -> bool {
        let tank = &self.tanks[i];
        let (lane, a0) = muzzle(tank, tank.dir);
        let (dx, dy) = tank.dir.delta();
        let first = a0.div_euclid(SUB);
        (0..16).any(|n| {
            let k = first + n * (dx + dy);
            (if tank.dir.horizontal() { self.level_at(k, lane) } else { self.level_at(lane, k) }) > 0
        })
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
        // Standing where an enemy is lined up for a shot is worth a detour.
        let chance = |x: i32, y: i32| if can_shoot && Dir::ALL.iter().any(|&d| self.aims_from(i, x * SUB, y * SUB, d) == Aim::Clear) { 80 } else { 0 };
        let mut best = (self.danger(i, tx, ty, can_shoot) + 3 - chance(tx, ty), None);
        for d in Dir::ALL {
            let (dx, dy) = d.delta();
            if !self.free_spot(i, tx + dx, ty + dy) {
                continue;
            }
            let cost = self.danger(i, tx + dx, ty + dy, can_shoot) + if Some(d) == toward { 0 } else { 4 } - chance(tx + dx, ty + dy);
            if cost < best.0 {
                best = (cost, Some(d));
            }
        }
        best.1
    }

    // Tanks

    fn step_tank(&mut self, i: usize, t: u32) {
        if !self.tanks[i].alive {
            let waiting = self.tanks[i].player || !self.reserve.is_empty();
            if waiting && t >= self.tanks[i].respawn_at && !self.spawn(i, t) {
                self.tanks[i].respawn_at = t + 1;
            }
            return;
        }
        let tank = &mut self.tanks[i];
        tank.acc += tank.spec.speed;
        let mut steps = tank.acc / SPEED_UNIT;
        tank.acc %= SPEED_UNIT;
        while let Some((tx, ty)) = tank.to {
            if steps == 0 {
                break;
            }
            steps -= 1;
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

    fn spawn(&mut self, i: usize, t: u32) -> bool {
        let player = self.tanks[i].player;
        let mut best: Option<(i32, i32, i32)> = None;
        for _ in 0..12 {
            // Enemies come in near the player, so the fight is where the player is.
            let tx = if player || !self.tanks[0].alive {
                self.rng.below((self.w - 2) as u32) as i32
            } else {
                (self.tanks[0].x / SUB + self.rng.below(2 * SPAWN_REACH as u32 + 1) as i32 - SPAWN_REACH).clamp(0, self.w - 3)
            };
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
                let traits = self.traits(player);
                let next = if player { None } else { self.reserve.pop() };
                let tank = &mut self.tanks[i];
                tank.traits = traits;
                if let Some((kind, carrier)) = next {
                    tank.kind = kind;
                    tank.carrier = carrier;
                    tank.spec = enemy_spec(kind);
                } else {
                    tank.spec = player_spec(tank.level);
                }
                tank.hp = tank.spec.hp;
                tank.acc = 0;
                tank.clearing = false;
                tank.alive = true;
                tank.x = tx * SUB;
                tank.y = ty * SUB;
                tank.dir = if player { Dir::Up } else { Dir::Down };
                tank.to = None;
                tank.path.clear();
                tank.think_at = 0;
                tank.digging = false;
                tank.aim_at = None;
                self.note_look(i, t);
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
        if !self.can_shoot(i, t) {
            return;
        }
        let tank = &self.tanks[i];
        let (d, tr, digging) = (tank.dir, tank.traits, tank.digging);
        let mut shoot = false;
        match self.aims(i, d) {
            Aim::No => self.tanks[i].seen[d as usize] = None,
            aim => {
                let since = *self.tanks[i].seen[d as usize].get_or_insert(t);
                let chance = if aim == Aim::Clear { tr.fire } else if tr.lead { 0 } else { tr.fire / 3 };
                shoot = t - since >= tr.reaction && self.rng.chance(chance);
            }
        }
        if shoot || self.rng.chance(tr.spray) || (digging && self.walls_ahead(i) && self.rng.chance(tr.dig)) {
            self.fire(i, t);
        }
    }

    fn decide(&mut self, i: usize, t: u32) {
        let tr = self.tanks[i].traits;

        let can_shoot = self.can_shoot(i, t);
        if tr.lead && can_shoot {
            // Shoot down a bullet that is coming straight at the barrel.
            if let Some(d) = self.intercept(i) {
                self.tanks[i].dir = d;
                self.fire(i, t);
                self.tanks[i].hold_until = t + 3;
                return;
            }
        }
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
                let chance = if aim == Aim::Clear { tr.fire * 4 } else if tr.lead { 0 } else { tr.fire * 4 / 3 };
                if t - since >= tr.reaction && self.rng.chance(chance.min(1000)) {
                    self.tanks[i].dir = d;
                    self.fire(i, t);
                    self.tanks[i].hold_until = t + 6;
                    return;
                }
            }
        }

        let tank = &self.tanks[i];
        if tank.clearing && tank.digging && tank.path.is_empty() && !self.walls_ahead(i) {
            // The lane is open: on to the next wall.
            self.tanks[i].think_at = t;
        }
        if t >= self.tanks[i].think_at {
            self.think(i, t);
        }
        let Some(&d) = self.tanks[i].path.front() else {
            if let Some(d) = self.tanks[i].aim_at {
                self.tanks[i].dir = d;
                self.tanks[i].digging = self.tanks[i].clearing;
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
                let wait = match (tank.aim_at, tank.traits.lead) {
                    (Some(_), true) if tank.clearing => (200, 200),
                    (Some(_), true) => (15, 30),
                    (Some(_), _) => (40, 80),
                    _ => (5, 25),
                };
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
        self.tanks[i].clearing = false;
        self.tanks[i].digging = false;
        let start = (mx.div_euclid(SUB), my.div_euclid(SUB));
        let planned = if tr.lead { self.plan(start) } else { None };
        let mission = if planned.is_none() && self.rng.chance(350) { self.clearing_spot() } else { None };
        let (max_x, max_y) = (self.w - 3, self.h - 3);
        let goal = match nearest {
            _ if planned.is_some() => {
                let (spot, face, clearing) = planned.unwrap();
                self.tanks[i].aim_at = face;
                self.tanks[i].clearing = clearing;
                spot
            }
            _ if mission.is_some() => {
                let (spot, face) = mission.unwrap();
                self.tanks[i].aim_at = Some(face);
                self.tanks[i].clearing = true;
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
        self.tanks[i].path = self.route(start, goal, if tr.lead { PLAYER_WALL_COST } else { WALL_COST });
        let wait = if !tr.lead {
            self.rng.range(40, 120)
        } else if self.tanks[i].clearing || self.item.is_some() {
            self.rng.range(12, 30)
        } else {
            self.rng.range(5, 9)
        };
        self.tanks[i].think_at = t + wait;
    }

    /// What the player does next, in order: pick up a star, go where an enemy can be shot,
    /// open the nearest wall. The goal is a tank position, the direction to face once there
    /// and whether the stop is for clearing walls.
    #[allow(clippy::type_complexity)]
    fn plan(&mut self, start: (i32, i32)) -> Option<((i32, i32, i32), Option<Dir>, bool)> {
        if let Some(n) = self.item {
            let (ax, ay) = self.items[n].at;
            return Some(((ax.div_euclid(SUB) - 1, ay.div_euclid(SUB) - 1, 0), None, false));
        }
        let aggression = self.tanks[0].traits.aggression;
        let enemy = self.tanks.iter().filter(|o| o.alive && !o.player).min_by_key(|o| (o.x - start.0 * SUB).abs() + (o.y - start.1 * SUB).abs());
        // Enemies come looking for the player, so it only goes to meet the ones that are near.
        let near = |o: &Tank| (o.x - start.0 * SUB).abs() + (o.y - start.1 * SUB).abs() < HUNT_RANGE;
        if let Some(o) = enemy.filter(|o| near(o)) {
            if self.rng.below(100) < aggression {
                if let Some((spot, face)) = self.hunt_spot(start) {
                    return Some((spot, Some(face), false));
                }
                let (ex, ey) = o.to.unwrap_or((o.x, o.y));
                return Some(((ex.div_euclid(SUB), ey.div_euclid(SUB), self.tanks[0].traits.standoff), None, false));
            }
        }
        self.wall_spot(start).map(|(spot, face)| (spot, Some(face), true))
    }

    /// The nearest tile close by where the player has an enemy lined up for a shot that
    /// cannot be dodged or that is not about to be answered, and which way to face there.
    fn hunt_spot(&self, start: (i32, i32)) -> Option<((i32, i32, i32), Dir)> {
        let mut best: Option<(i32, (i32, i32, i32), Dir)> = None;
        for ty in (start.1 - HUNT_TILES).max(0)..=(start.1 + HUNT_TILES).min(self.h - 3) {
            for tx in (start.0 - HUNT_TILES).max(0)..=(start.0 + HUNT_TILES).min(self.w - 3) {
                let walk = (tx - start.0).abs() + (ty - start.1).abs();
                if !self.free_spot(0, tx, ty) || best.map_or(false, |b| walk >= b.0) {
                    continue;
                }
                let Some(face) = Dir::ALL.into_iter().find(|&d| self.aims_from(0, tx * SUB, ty * SUB, d) == Aim::Clear) else { continue };
                if self.threat(true, tx * SUB, ty * SUB, self.tanks[0].traits.look).is_none() {
                    best = Some((walk, (tx, ty, 0), face));
                }
            }
        }
        best.map(|(_, spot, face)| (spot, face))
    }

    /// The nearest place from where the barrel points at a wall with nothing in between.
    fn wall_spot(&mut self, start: (i32, i32)) -> Option<((i32, i32, i32), Dir)> {
        let mut best: Option<(i32, (i32, i32, i32), Dir)> = None;
        for wall in &self.walls {
            let (wx, wy) = wall.tile;
            if self.level_at(wx, wy) == 0 {
                continue;
            }
            for face in Dir::ALL {
                let (dx, dy) = face.delta();
                for k in 0..=6 {
                    // The center of the tank is k + 2 tiles before the wall.
                    let (cx, cy) = (wx - dx * (k + 2), wy - dy * (k + 2));
                    let (sx, sy) = (cx - 1, cy - 1);
                    if self.can_stand(sx, sy) && self.walls_under(sx, sy) == 0 {
                        let score = (sx - start.0).abs() + (sy - start.1).abs() + k;
                        if best.map_or(true, |b| score < b.0) {
                            best = Some((score, (sx, sy, 0), face));
                        }
                        break;
                    }
                    // Something solid is in the way: this side is no good.
                    if (1..=k + 1).any(|n| self.level_at(wx - dx * n, wy - dy * n) > 0) {
                        break;
                    }
                }
            }
        }
        best.map(|(_, spot, face)| (spot, face))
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
    fn route(&self, start: (i32, i32), (gx, gy, radius): (i32, i32, i32), wall_cost: u32) -> VecDeque<Dir> {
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
                let next = d + 1 + wall_cost * self.walls_under(nx, ny);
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
        for t in 0..replay.ticks as usize {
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
            sim.bullets(t);
        }
        assert!(sim.tanks[0].bullets.is_empty());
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
            sim.bullets(t);
            if sim.tanks[0].bullets.is_empty() {
                met = true;
                break;
            }
        }
        assert!(met, "the bullets flew through each other");
        assert!(sim.tanks[1].bullets.is_empty() && sim.deaths.is_empty());
        // They end where they meet, between the two tanks.
        let (a, b) = (&sim.shots[0], &sim.shots[1]);
        assert!(a.to.0 > a.from.0 && b.to.0 < b.from.0 && (a.to.0 - b.to.0).abs() < SUB);
    }

    #[test]
    fn the_match_ends_when_the_walls_and_the_reserve_are_gone() {
        for seed in 0..3 {
            let replay = check(&year(), seed);
            assert!(replay.ticks < MAX_TICKS, "seed {seed} hit the cap");
            assert!(replay.walls.iter().all(|w| w.hits.last().map_or(false, |h| h.1 == 0)), "a wall is left");
            assert_eq!(deaths_of(&replay, false), RESERVE);
        }
    }

    #[test]
    fn enemy_kinds_differ_and_armor_takes_four_hits() {
        assert!(enemy_spec(Kind::Fast).speed > enemy_spec(Kind::Basic).speed);
        assert!(enemy_spec(Kind::Power).bullet > enemy_spec(Kind::Armor).bullet);
        let mut sim = Sim::new(&empty(), 1);
        place(&mut sim, 1, 10, 2, Dir::Down);
        sim.tanks[1].hp = enemy_spec(Kind::Armor).hp;
        for t in 0..3 {
            sim.hit(1, t);
            assert!(sim.tanks[1].alive);
        }
        sim.hit(1, 3);
        assert!(!sim.tanks[1].alive);
    }

    #[test]
    fn a_flashing_tank_drops_a_star_that_upgrades_the_player_up_to_level_three() {
        let mut sim = Sim::new(&empty(), 1);
        place(&mut sim, 1, 10, 2, Dir::Down);
        sim.tanks[1].carrier = true;
        sim.hit(1, 5);
        assert!(!sim.tanks[1].carrier && sim.item.is_some());
        for t in 6..10 {
            if sim.item.is_none() {
                sim.drop_star(t);
            }
            let (ix, iy) = sim.items[sim.item.unwrap()].at;
            place(&mut sim, 0, ix.div_euclid(SUB) - 1, iy.div_euclid(SUB) - 1, Dir::Up);
            sim.pick_up(t);
            assert!(sim.item.is_none());
        }
        let p = &sim.tanks[0];
        assert_eq!((p.level, p.spec.limit, p.spec.power), (3, 2, 2));
        sim.kill(0, 11);
        assert_eq!(sim.tanks[0].level, 0);
    }

    #[test]
    fn walls_take_one_hit_for_the_pale_levels_and_two_for_the_dark_ones() {
        assert_eq!([shade(4, 2), shade(4, 1), shade(4, 0), shade(3, 1), shade(2, 1), shade(1, 1)], [4, 2, 0, 1, 2, 1]);
    }

    #[test]
    fn the_player_shoots_down_a_bullet_coming_straight_at_it() {
        let mut sim = Sim::new(&empty(), 1);
        place(&mut sim, 0, 40, 12, Dir::Down);
        place(&mut sim, 1, 40, 2, Dir::Down);
        sim.fire(1, 0);
        let face = sim.intercept(0).expect("the bullet was not seen");
        assert_eq!(face, Dir::Up);
        sim.tanks[0].dir = face;
        sim.fire(0, 0);
        for t in 1..100 {
            sim.bullets(t);
        }
        assert!(sim.deaths.is_empty() && sim.tanks[0].bullets.is_empty() && sim.tanks[1].bullets.is_empty());
    }
}
