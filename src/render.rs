//! Draws a match as a looping animated SVG. Everything is CSS keyframes, because GitHub
//! shows the file through `<img>` where scripts do not run. Times are ticks, the keyframe
//! percentages are tick / TICKS, and each tank, bullet slot and explosion slot is one element.

use crate::battle::{Dir, Frame, Replay, Track, SIZE, SUB, TICKS};
use crate::output::{Output, Palette};
use std::fmt::Write;

const TILE: f32 = 7.0;
/// One tile around the arena, so a bullet that leaves it ends at the edge of the image.
const PAD: f32 = TILE;
const TICK_SECS: f32 = 0.05;
/// The tank sprite is drawn in a 12 unit box and fills its footprint of 3 tiles.
const TANK_SCALE: f32 = 3.0 * TILE / 12.0;
const EXPLOSION: u32 = 8;

type Stops = Vec<(f32, String)>;

/// Subunits to SVG units.
fn px(sub: i32) -> f32 {
    PAD + sub as f32 * TILE / SUB as f32
}

fn degrees(dir: Dir) -> u32 {
    match dir {
        Dir::Up => 0,
        Dir::Right => 90,
        Dir::Down => 180,
        Dir::Left => 270,
    }
}

fn translate(x: i32, y: i32) -> String {
    format!("transform:translate({:.1}px,{:.1}px)", px(x), px(y))
}

struct Colors {
    player: String,
    enemy: String,
    walls: [String; 5], // level 0 is the open floor, which is transparent
}

fn colors(out: &Output) -> Colors {
    let (player, enemy, walls): (&str, &str, [&str; 4]) = match out.palette {
        Palette::GithubDark => ("#f2c94c", "#9aa4b2", ["#01311f", "#034525", "#0f6d31", "#00c647"]),
        Palette::Github | Palette::GithubLight => ("#d9a400", "#57606a", ["#9be9a8", "#40c463", "#30a14e", "#216e39"]),
    };
    let mut walls = [
        "transparent".to_string(),
        walls[0].to_string(),
        walls[1].to_string(),
        walls[2].to_string(),
        walls[3].to_string(),
    ];
    if let Some(custom) = &out.color_walls {
        walls[1..].clone_from_slice(&custom[1..]);
    }
    Colors {
        player: out.color_tank.clone().unwrap_or_else(|| player.to_string()),
        enemy: out.color_enemy.clone().unwrap_or_else(|| enemy.to_string()),
        walls,
    }
}

fn keyframes(css: &mut String, name: &str, stops: &Stops) {
    write!(css, "@keyframes {name}{{").unwrap();
    for (tick, value) in stops {
        write!(css, "{:.4}%{{{value}}}", tick / TICKS as f32 * 100.0).unwrap();
    }
    css.push('}');
}

fn animate(css: &mut String, name: &str, stops: &Stops) {
    keyframes(css, name, stops);
    write!(css, ".{name}{{animation-name:{name}}}").unwrap();
}

/// Drops the points that lie on the straight line between their neighbours, since the
/// browser draws that line anyway. A tank driving on keeps one stop for the whole run.
fn straighten(points: &[(u32, i32, i32)]) -> Vec<(u32, i32, i32)> {
    (0..points.len())
        .filter(|&i| {
            if i == 0 || i == points.len() - 1 {
                return true;
            }
            let ((t0, x0, y0), (t1, x1, y1), (t2, x2, y2)) = (points[i - 1], points[i], points[i + 1]);
            let (a, b) = ((t1 - t0) as i64, (t2 - t1) as i64);
            (x1 - x0) as i64 * b != (x2 - x1) as i64 * a || (y1 - y0) as i64 * b != (y2 - y1) as i64 * a
        })
        .map(|i| points[i])
        .collect()
}

/// A value that holds until the next stop, one stop per change.
fn changes<T: PartialEq + Copy>(frames: &[Frame], pick: impl Fn(&Frame) -> T, show: impl Fn(T) -> String) -> Stops {
    let mut stops = Vec::new();
    let mut last = None;
    for (t, frame) in frames.iter().enumerate() {
        let value = pick(frame);
        if last != Some(value) {
            stops.push((t as f32, show(value)));
            last = Some(value);
        }
    }
    stops
}

fn tank_svg(css: &mut String, slot: usize, track: &Track, color: &str) -> String {
    let center = |f: &Frame| (f.x + SIZE / 2, f.y + SIZE / 2);
    let mut points: Vec<_> = track
        .frames
        .iter()
        .enumerate()
        .map(|(t, f)| (t as u32, center(f).0, center(f).1))
        .collect();
    points.push((TICKS, points.last().unwrap().1, points.last().unwrap().2)); // 100%, no glide back
    let stops = straighten(&points).into_iter().map(|(t, x, y)| (t as f32, translate(x, y))).collect();
    animate(css, &format!("tp{slot}"), &stops);
    animate(css, &format!("tr{slot}"), &changes(&track.frames, |f| f.dir as u8, |d| {
        let dir = [Dir::Up, Dir::Right, Dir::Down, Dir::Left][d as usize];
        format!("transform:rotate({}deg)", degrees(dir))
    }));
    animate(css, &format!("ta{slot}"), &changes(&track.frames, |f| f.alive, |a| format!("opacity:{}", a as u8)));

    let first = &track.frames[0];
    let (x, y) = (px(center(first).0), px(center(first).1));
    format!(
        r#"<g class="a lin tp{slot}" transform="translate({x:.1} {y:.1})"><g class="a hold ta{slot}"><g class="a hold tr{slot}"><g transform="scale({TANK_SCALE:.3})" fill="{color}"><rect x="-6" y="-5" width="3" height="11" opacity=".7"/><rect x="3" y="-5" width="3" height="11" opacity=".7"/><rect x="-3" y="-3" width="6" height="9"/><rect x="-1" y="-6" width="2" height="5"/></g></g></g></g>
"#
    )
}

pub fn render(replay: &Replay, out: &Output) -> String {
    let colors = colors(out);
    let last = TICKS - 1;

    let mut css = String::new();
    css.push_str(".a{animation-iteration-count:infinite}.lin{animation-timing-function:linear}.hold{animation-timing-function:step-end}");
    write!(css, ".a{{animation-duration:{:.3}s}}", TICKS as f32 * TICK_SECS).unwrap();
    css.push_str("@media (prefers-reduced-motion:reduce){.a{animation:none}}");

    // Walls change color one hit point at a time. Open floor is not drawn.
    let mut walls = String::new();
    for (n, wall) in replay.walls.iter().enumerate() {
        let (x, y) = (PAD + wall.tile.0 as f32 * TILE, PAD + wall.tile.1 as f32 * TILE);
        let class = if wall.hits.is_empty() {
            String::new()
        } else {
            let mut stops = vec![(0.0, format!("fill:{}", colors.walls[wall.level as usize]))];
            stops.extend(wall.hits.iter().map(|&(t, l)| (t as f32, format!("fill:{}", colors.walls[l as usize]))));
            animate(&mut css, &format!("w{n}"), &stops);
            format!(r#" class="a hold w{n}""#)
        };
        writeln!(
            walls,
            r#"<rect{class} x="{x}" y="{y}" width="{TILE}" height="{TILE}" rx="1.5" fill="{}"/>"#,
            colors.walls[wall.level as usize]
        )
        .unwrap();
    }

    let mut tanks = String::new();
    let mut bullets = String::new();
    let mut explosions = String::new();
    for (slot, track) in replay.tanks.iter().enumerate() {
        let color = if track.player { &colors.player } else { &colors.enemy };
        tanks.push_str(&tank_svg(&mut css, slot, track, color));

        // One bullet element per tank, since a tank has one bullet in flight at a time.
        let mut stops = Stops::new();
        for shot in replay.shots.iter().filter(|s| s.slot == slot && s.t1 < last) {
            let (t0, t1) = (shot.t0 as f32, shot.t1 as f32);
            let (from, to) = (translate(shot.from.0, shot.from.1), translate(shot.to.0, shot.to.1));
            stops.push((t0 - 1.0, format!("opacity:0;{from}")));
            stops.push((t0, format!("opacity:1;{from}")));
            stops.push((t1, format!("opacity:1;{to}")));
            stops.push((t1 + 1.0, format!("opacity:0;{to}")));
        }
        if !stops.is_empty() {
            animate(&mut css, &format!("bu{slot}"), &stops);
            write!(bullets, r#"<g class="a lin bu{slot}" opacity="0"><rect x="-1.25" y="-1.25" width="2.5" height="2.5" fill="{color}"/></g>"#).unwrap();
        }

        let mut stops = Stops::new();
        for death in replay.deaths.iter().filter(|d| d.slot == slot && d.tick + EXPLOSION < last) {
            let (t, (x, y)) = (death.tick as f32, death.at);
            let at = translate(x, y);
            stops.push((t - 1.0, format!("opacity:0;{at} scale(.3)")));
            stops.push((t, format!("opacity:1;{at} scale(.3)")));
            stops.push((t + EXPLOSION as f32, format!("opacity:0;{at} scale(1.8)")));
        }
        if !stops.is_empty() {
            animate(&mut css, &format!("ex{slot}"), &stops);
            write!(explosions, r##"<g class="a lin ex{slot}" opacity="0"><circle r="7" fill="#ff9d2e"/><circle r="3.5" fill="#fff4c2"/></g>"##).unwrap();
        }
    }

    let width = replay.w as f32 * TILE + PAD * 2.0;
    let height = replay.h as f32 * TILE + PAD * 2.0;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-labelledby="t">
<title id="t">Tanks fighting a Battle City match around a GitHub contribution graph</title>
<style>{css}</style>
{walls}{tanks}{bullets}
{explosions}
</svg>
"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::battle::simulate;
    use crate::grid::Grid;

    fn svg(text: &str, spec: &str, seed: u64) -> String {
        render(&simulate(&Grid::from_text(text), seed), &Output::parse(spec).unwrap())
    }

    const MAP: &str = "..21...\n.1.4.2.\n.......\n3..1..3\n.......\n2.4.1.2\n.......";

    #[test]
    fn keyframe_times_never_go_backwards() {
        let svg = svg(MAP, "a.svg", 7);
        for block in svg.split("@keyframes ").skip(1) {
            let block = &block[..block.find("}}").unwrap()];
            let times: Vec<f32> = block
                .split('%')
                .filter_map(|part| part.rsplit(['{', '}']).next()?.parse().ok())
                .collect();
            assert!(times.windows(2).all(|w| w[0] <= w[1]), "{block}");
            assert!(times.iter().all(|&t| (0.0..=100.0).contains(&t)), "{block}");
        }
    }

    #[test]
    fn colors_apply_and_floor_is_not_drawn() {
        let dark = svg(MAP, "a.svg?palette=github-dark", 7);
        assert!(dark.contains("#f2c94c") && dark.contains("#9aa4b2") && dark.contains("fill:transparent"));
        let custom = svg(MAP, "a.svg?color_tank=#123456&color_enemy=#654321&color_walls=#000000,#111111,#222222,#333333,#444444", 7);
        assert!(custom.contains("#123456") && custom.contains("#654321") && custom.contains("#111111"));
        assert!(!custom.contains("#000000") && custom.contains("prefers-reduced-motion"));
        assert_eq!(dark.matches("<rect class=").count() + dark.matches("<rect x=\"").count() > 0, true);
    }

    #[test]
    fn same_seed_same_svg_other_seed_other_match() {
        assert_eq!(svg(MAP, "a.svg", 1), svg(MAP, "a.svg", 1));
        assert_ne!(svg(MAP, "a.svg", 1), svg(MAP, "a.svg", 2));
    }
}
