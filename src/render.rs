//! Draws a plan as a looping animated SVG. Everything is CSS keyframes, because GitHub
//! shows the file through `<img>` where scripts do not run. Time is counted in ticks,
//! a step of the tank is one tick, and the keyframe percentages are tick / total ticks.

use crate::grid::{Grid, ROWS};
use crate::output::{Output, Palette};
use crate::planner::{first_wall, step, Action, Cell, Dir, Plan};
use std::fmt::Write;

const CELL: f32 = 12.0;
const PITCH: f32 = 14.0;
const PAD: f32 = 8.0;
/// The tank sprite is drawn in a 12 unit cell and scaled up a little.
const TANK_SCALE: f32 = 1.4;
/// Ticks of rest before the first action and after the last one.
const LEAD: f32 = 6.0;
const HOLD: f32 = 24.0;
/// Bullet speed in units per tick. The tank itself moves 14 units per tick.
const BULLET_SPEED: f32 = 56.0;
/// Pause after a bullet lands, so two shots in a row never share a keyframe time.
const RECOIL: f32 = 0.2;

fn center((col, row): Cell) -> (f32, f32) {
    (PAD + col as f32 * PITCH + CELL / 2.0, PAD + row as f32 * PITCH + CELL / 2.0)
}

fn degrees(dir: Dir) -> u32 {
    match dir {
        Dir::Up => 0,
        Dir::Right => 90,
        Dir::Down => 180,
        Dir::Left => 270,
    }
}

fn delta(dir: Dir) -> (f32, f32) {
    match dir {
        Dir::Up => (0.0, -1.0),
        Dir::Right => (1.0, 0.0),
        Dir::Down => (0.0, 1.0),
        Dir::Left => (-1.0, 0.0),
    }
}

/// Fill for each wall level. Level 0 is open floor, which is transparent.
fn palette(out: &Output) -> (String, [String; 5]) {
    let (tank, walls): (&str, [&str; 5]) = match out.palette {
        Palette::GithubDark => ("#f2c94c", ["", "#01311f", "#034525", "#0f6d31", "#00c647"]),
        Palette::Github | Palette::GithubLight => ("#d9a400", ["", "#9be9a8", "#40c463", "#30a14e", "#216e39"]),
    };
    let mut walls = walls.map(String::from);
    if let Some(custom) = &out.color_walls {
        walls = std::array::from_fn(|i| custom[i].clone());
    }
    walls[0] = "transparent".to_string();
    (out.color_tank.clone().unwrap_or_else(|| tank.to_string()), walls)
}

/// One `@keyframes` block from (tick, value) stops.
fn keyframes(css: &mut String, name: &str, total: f32, stops: &[(f32, String)]) {
    write!(css, "@keyframes {name}{{").unwrap();
    for (tick, value) in stops {
        write!(css, "{:.4}%{{{value}}}", tick / total * 100.0).unwrap();
    }
    css.push('}');
}

fn translate((x, y): (f32, f32)) -> String {
    format!("transform:translate({x:.1}px,{y:.1}px)")
}

pub fn render(grid: &Grid, plan: &Plan, out: &Output) -> String {
    let (tank_color, wall_colors) = palette(out);

    // Replay the plan once to collect what the animation needs.
    let mut field = grid.clone();
    field.clear(plan.start.0, plan.start.1);
    let initial = field.clone();
    let mut at = plan.start;
    let mut facing = Dir::Up;
    let mut clock = LEAD;
    let mut positions = vec![(0.0, center(at)), (clock, center(at))];
    let mut turns = vec![(0.0, Dir::Up)];
    // (start tick, flight ticks, from, to)
    let mut shots: Vec<(f32, f32, (f32, f32), (f32, f32))> = Vec::new();
    let mut hits: Vec<Vec<(f32, u8)>> = vec![Vec::new(); grid.cols * ROWS];
    for action in &plan.actions {
        let (Action::Move(dir) | Action::Fire(dir)) = *action;
        if dir != facing {
            facing = dir;
            turns.push((clock, dir));
        }
        match *action {
            Action::Move(dir) => {
                at = step(&field, at, dir).expect("plan moves inside the grid");
                clock += 1.0;
                positions.push((clock, center(at)));
            }
            Action::Fire(dir) => {
                let wall = first_wall(&field, at, dir).expect("plan shoots at a wall");
                field.hit(wall.0, wall.1);
                let cells = wall.0.abs_diff(at.0) + wall.1.abs_diff(at.1);
                let to_wall = cells as f32 * PITCH - CELL / 2.0;
                let muzzle = (TANK_SCALE * 8.0).min(to_wall);
                let (dx, dy) = delta(dir);
                let (cx, cy) = center(at);
                let flight = ((to_wall - muzzle) / BULLET_SPEED).max(0.15);
                shots.push((clock, flight, (cx + dx * muzzle, cy + dy * muzzle), (cx + dx * to_wall, cy + dy * to_wall)));
                hits[wall.0 * ROWS + wall.1].push((clock + flight, field.level(wall.0, wall.1)));
                clock += (flight + RECOIL).max(1.0);
                positions.push((clock, center(at)));
            }
        }
    }
    let total = clock + HOLD;
    positions.push((total, center(at)));
    // Long matches run faster so the loop stays around a minute at most.
    let tick_secs = (60.0 / total).clamp(0.02, 0.12);

    let mut css = String::new();
    css.push_str(
        ".a{animation-iteration-count:infinite}.lin{animation-timing-function:linear}.hold{animation-timing-function:step-end}\
         .tp{animation-name:tp}.tr{animation-name:tr}.bp{animation-name:bp}.bo{animation-name:bo}",
    );
    write!(css, ".a{{animation-duration:{:.3}s}}", total * tick_secs).unwrap();
    css.push_str("@media (prefers-reduced-motion:reduce){.a{animation:none}}");

    // Tank position is linear between stops, so a stop between two equal values is redundant.
    let stops: Vec<_> = positions
        .iter()
        .enumerate()
        .filter(|&(i, &(_, p))| i == 0 || i == positions.len() - 1 || p != positions[i - 1].1 || p != positions[i + 1].1)
        .map(|(_, &(t, p))| (t, translate(p)))
        .collect();
    keyframes(&mut css, "tp", total, &stops);
    let stops: Vec<_> = turns.iter().map(|&(t, d)| (t, format!("transform:rotate({}deg)", degrees(d)))).collect();
    keyframes(&mut css, "tr", total, &stops);

    if !shots.is_empty() {
        let mut fly = Vec::new();
        let mut show = vec![(0.0, "opacity:0".to_string())];
        for &(tick, flight, from, to) in &shots {
            fly.push((tick, translate(from)));
            fly.push((tick + flight, translate(to)));
            show.push((tick, "opacity:1".to_string()));
            show.push((tick + flight, "opacity:0".to_string()));
        }
        keyframes(&mut css, "bp", total, &fly);
        keyframes(&mut css, "bo", total, &show);
    }

    // Walls change color one hit point at a time. Open floor is not drawn.
    let mut cells = String::new();
    for col in 0..grid.cols {
        for row in 0..ROWS {
            let level = initial.level(col, row) as usize;
            if level == 0 {
                continue;
            }
            let (x, y) = (PAD + col as f32 * PITCH, PAD + row as f32 * PITCH);
            let changes = &hits[col * ROWS + row];
            let name = format!("w{col}_{row}");
            let mut stops = vec![(0.0, format!("fill:{}", wall_colors[level]))];
            stops.extend(changes.iter().map(|&(t, l)| (t, format!("fill:{}", wall_colors[l as usize]))));
            keyframes(&mut css, &name, total, &stops);
            write!(css, ".{name}{{animation-name:{name}}}").unwrap();
            writeln!(
                cells,
                r#"<rect class="a hold {name}" x="{x}" y="{y}" width="{CELL}" height="{CELL}" rx="2" fill="{}"/>"#,
                wall_colors[level]
            )
            .unwrap();
        }
    }

    let width = PAD * 2.0 + grid.cols as f32 * PITCH - (PITCH - CELL);
    let height = PAD * 2.0 + ROWS as f32 * PITCH - (PITCH - CELL);
    let (sx, sy) = center(plan.start);
    let bullet = if shots.is_empty() {
        String::new()
    } else {
        format!(
            r#"<g class="a lin bp"><g class="a hold bo" opacity="0"><rect x="-1.5" y="-1.5" width="3" height="3" fill="{tank_color}"/></g></g>"#
        )
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-labelledby="t">
<title id="t">A tank clearing a GitHub contribution graph in Battle City</title>
<style>{css}</style>
{cells}<g class="a lin tp" transform="translate({sx:.1} {sy:.1})"><g class="a hold tr"><g transform="scale({TANK_SCALE})" fill="{tank_color}"><rect x="-6" y="-6" width="3" height="12" opacity=".7"/><rect x="3" y="-6" width="3" height="12" opacity=".7"/><rect x="-3" y="-4" width="6" height="8"/><rect x="-1" y="-8" width="2" height="5"/></g></g></g>
{bullet}</svg>
"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planner::plan;

    fn svg(text: &str, spec: &str) -> String {
        let grid = Grid::from_text(text);
        render(&grid, &plan(&grid), &Output::parse(spec).unwrap())
    }

    #[test]
    fn keyframe_times_never_go_backwards() {
        let svg = svg("..21...\n.1.4.2.\n.......\n3..1..3\n.......\n2.4.1.2\n.......", "a.svg");
        for block in svg.split("@keyframes ").skip(1) {
            let block = &block[..block.find("}}").unwrap()];
            let times: Vec<f32> = block
                .split('%')
                .filter_map(|part| part.rsplit(['{', '}']).next()?.parse().ok())
                .collect();
            assert!(times.windows(2).all(|w| w[0] <= w[1]), "{block}");
            if !block.starts_with("bp") {
                assert_eq!(times[0], 0.0, "{block}"); // the bullet is hidden until its first shot
            }
        }
    }

    #[test]
    fn floor_is_transparent_and_colors_apply() {
        let map = "..1\n...\n...\n...\n...\n...\n...";
        let dark = svg(map, "a.svg?palette=github-dark");
        assert!(dark.contains("#01311f") && dark.contains("#f2c94c") && dark.contains("fill:transparent"));
        assert!(!dark.contains("#161b22"), "floor must not be drawn");
        let custom = svg(map, "a.svg?color_tank=#123456&color_walls=#000000,#111111,#222222,#333333,#444444");
        assert!(custom.contains("#123456") && custom.contains("#111111") && !custom.contains("#000000"));
        assert!(custom.contains("prefers-reduced-motion"));
    }

    #[test]
    fn empty_grid_has_no_bullet() {
        let svg = svg(".\n.\n.\n.\n.\n.\n.", "a.svg");
        assert!(!svg.contains("@keyframes bp") && !svg.contains("<rect class"));
    }
}
