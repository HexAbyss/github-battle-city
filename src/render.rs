//! Draws a match as a looping animated SVG. Everything is CSS keyframes, because GitHub
//! shows the file through `<img>` where scripts do not run. Times are ticks, the keyframe
//! percentages are tick / the length of the match, and each tank, bullet slot and explosion
//! slot is one element.

use crate::battle::{Dir, Frame, Look, Replay, Track, SIZE, SUB};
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

/// The style sheet, and the length of the match that turns ticks into percentages.
struct Css {
    text: String,
    ticks: f32,
}

impl Css {
    fn animate(&mut self, name: &str, stops: &Stops) {
        write!(self.text, "@keyframes {name}{{").unwrap();
        for (tick, value) in stops {
            write!(self.text, "{:.3}%{{{value}}}", tick / self.ticks * 100.0).unwrap();
        }
        write!(self.text, "}}.{name}{{animation-name:{name}}}").unwrap();
    }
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

/// The shapes of a tank in a 12 unit box, barrel up. Enemies: basic, fast (slim and pointed),
/// power (thick barrel), armor (wide, with a plate that fades as it takes hits). The player
/// follows the four models of the original: a small tank with a short barrel, then a longer
/// barrel, a thick gun, and finally a full size armored body.
fn sprite(player: bool, kind: u8) -> &'static str {
    const BASIC: &str = r#"<rect x="-6" y="-5" width="3" height="11" opacity=".7"/><rect x="3" y="-5" width="3" height="11" opacity=".7"/><rect x="-3" y="-3" width="6" height="9"/><rect x="-1" y="-6" width="2" height="5"/>"#;
    match (player, kind) {
        (true, 0) => r#"<rect x="-5" y="-3" width="2" height="8" opacity=".7"/><rect x="3" y="-3" width="2" height="8" opacity=".7"/><rect x="-3" y="-2" width="6" height="7"/><rect x="-.5" y="-5" width="1" height="4"/>"#,
        (true, 1) => r#"<rect x="-5" y="-4" width="2" height="10" opacity=".7"/><rect x="3" y="-4" width="2" height="10" opacity=".7"/><rect x="-3" y="-3" width="6" height="8"/><rect x="-.5" y="-6" width="1" height="6"/>"#,
        (true, 2) => r#"<rect x="-6" y="-5" width="3" height="11" opacity=".7"/><rect x="3" y="-5" width="3" height="11" opacity=".7"/><rect x="-3" y="-3" width="6" height="9"/><rect x="-.5" y="-4" width="1" height="3"/><rect x="-1.5" y="-6" width="3" height="3"/>"#,
        (true, 3) => r#"<rect x="-6" y="-6" width="3" height="12" opacity=".7"/><rect x="3" y="-6" width="3" height="12" opacity=".7"/><rect x="-4" y="-4" width="8" height="10"/><rect x="-1" y="-6" width="2" height="3"/>"#,
        (false, 1) => r#"<rect x="-5.5" y="-5" width="2" height="11" opacity=".7"/><rect x="3.5" y="-5" width="2" height="11" opacity=".7"/><polygon points="-3,6 -3,-2 0,-5 3,-2 3,6"/><rect x="-.5" y="-6" width="1" height="4"/>"#,
        (false, 2) => r#"<rect x="-6" y="-5" width="3" height="11" opacity=".7"/><rect x="3" y="-5" width="3" height="11" opacity=".7"/><rect x="-2.5" y="-2" width="5" height="8"/><rect x="-1.8" y="-6" width="3.6" height="5"/>"#,
        (false, 3) => r#"<rect x="-6" y="-6" width="3" height="12" opacity=".7"/><rect x="3" y="-6" width="3" height="12" opacity=".7"/><rect x="-4" y="-4" width="8" height="10"/><rect x="-1" y="-6" width="2" height="3"/>"#,
        _ => BASIC,
    }
}

/// The colors flashing tanks alternate with.
const FLASH: &str = "#e5484d";
/// The two colors an armored tank flickers with while it has hits to spare.
const GREEN: &str = "#2da44e";
const YELLOW: &str = "#e7a21f";

fn tank_svg(css: &mut Css, slot: usize, track: &Track, color: &str) -> String {
    let center = |f: &Frame| (f.x + SIZE / 2, f.y + SIZE / 2);
    let ticks = css.ticks as u32;
    let mut points: Vec<_> = track
        .frames
        .iter()
        .enumerate()
        .map(|(t, f)| (t as u32, center(f).0, center(f).1))
        .collect();
    points.push((ticks, points.last().unwrap().1, points.last().unwrap().2)); // 100%, no glide back
    let stops = straighten(&points).into_iter().map(|(t, x, y)| (t as f32, translate(x, y))).collect();
    css.animate(&format!("tp{slot}"), &stops);
    css.animate(&format!("tr{slot}"), &changes(&track.frames, |f| f.dir as u8, |d| {
        let dir = [Dir::Up, Dir::Right, Dir::Down, Dir::Left][d as usize];
        format!("transform:rotate({}deg)", degrees(dir))
    }));
    css.animate(&format!("ta{slot}"), &changes(&track.frames, |f| f.alive, |a| format!("opacity:{}", a as u8)));

    // One group per way the tank is drawn, shown while the tank looks like that.
    let mut variants: Vec<(u8, bool)> = Vec::new();
    for (_, look) in &track.looks {
        if !variants.contains(&(look.sprite, look.flash)) {
            variants.push((look.sprite, look.flash));
        }
    }
    let mut drawn = String::new();
    for (n, &(kind, flash)) in variants.iter().enumerate() {
        let mut stops = Stops::new();
        let mut last = None;
        for &(t, look) in std::iter::once(&(0, Look { sprite: 255, flash: false, hp: 0 })).chain(&track.looks) {
            let shown = (look.sprite, look.flash) == (kind, flash);
            if last != Some(shown) {
                stops.push((t as f32, format!("opacity:{}", shown as u8)));
                last = Some(shown);
            }
        }
        // A look that starts at tick 0 replaces the hidden start.
        if stops.len() > 1 && stops[0].0 == stops[1].0 {
            stops.remove(0);
        }
        let name = format!("v{slot}_{n}");
        css.animate(&name, &stops);
        if !track.player && kind == 3 && !flash {
            // An armored tank flickers between two colors that say how many hits it has left.
            let mut hps = String::new();
            for hp in 1..=4u8 {
                let mut hp_stops = Stops::new();
                let mut last = None;
                for &(t, look) in &track.looks {
                    let shown = look.sprite == 3 && look.hp.clamp(1, 4) == hp;
                    if last != Some(shown) {
                        hp_stops.push((t as f32, format!("opacity:{}", shown as u8)));
                        last = Some(shown);
                    }
                }
                css.animate(&format!("hp{slot}_{n}_{hp}"), &hp_stops);
                let flicker = if hp > 1 { format!(r#" class="ab{hp}""#) } else { String::new() };
                write!(hps, r#"<g class="a hold hp{slot}_{n}_{hp}" opacity="0"><g{flicker} fill="{color}">{}</g></g>"#, sprite(false, 3)).unwrap();
            }
            write!(drawn, r#"<g class="a hold {name}" opacity="0">{hps}</g>"#).unwrap();
            continue;
        }
        let flashing = if flash { r#" class="fl""# } else { "" };
        write!(drawn, r#"<g class="a hold {name}" opacity="0"><g{flashing} fill="{color}">{}</g></g>"#, sprite(track.player, kind)).unwrap();
    }

    let first = &track.frames[0];
    let (x, y) = (px(center(first).0), px(center(first).1));
    format!(
        r#"<g class="a lin tp{slot}" transform="translate({x:.1} {y:.1})"><g class="a hold ta{slot}"><g class="a hold tr{slot}"><g transform="scale({TANK_SCALE:.3})">{drawn}</g></g></g></g>
"#
    )
}

pub fn render(replay: &Replay, out: &Output) -> String {
    let colors = colors(out);
    let ticks = replay.ticks;
    let last = ticks - 1;

    let mut css = Css { text: String::new(), ticks: ticks as f32 };
    css.text.push_str(".a{animation-iteration-count:infinite}.lin{animation-timing-function:linear}.hold{animation-timing-function:step-end}");
    write!(css.text, ".a{{animation-duration:{:.3}s}}", ticks as f32 * TICK_SECS).unwrap();
    // Flashing tanks and the star blink on a short loop of their own.
    write!(
        css.text,
        "@keyframes fl{{0%{{fill:{}}}50%{{fill:{FLASH}}}}}.fl{{animation:fl .267s steps(1) infinite}}@keyframes bk{{50%{{opacity:0}}}}.bk{{animation:bk .4s steps(1) infinite}}",
        colors.enemy
    )
    .unwrap();
    // Armored tanks flicker in the colors of the original: its hit points tell which pair.
    for (hp, first, second) in [(4, colors.enemy.as_str(), GREEN), (3, colors.enemy.as_str(), YELLOW), (2, GREEN, YELLOW)] {
        write!(css.text, "@keyframes ab{hp}{{0%{{fill:{first}}}50%{{fill:{second}}}66.667%{{fill:{first}}}83.333%{{fill:{second}}}}}.ab{hp}{{animation:ab{hp} .1s steps(1) infinite}}").unwrap();
    }
    css.text.push_str("@media (prefers-reduced-motion:reduce){.a,.fl,.bk,.ab2,.ab3,.ab4{animation:none}}");

    // Walls change color one hit point at a time. Open floor is not drawn.
    let mut walls = String::new();
    for (n, wall) in replay.walls.iter().enumerate() {
        let (x, y) = (PAD + wall.tile.0 as f32 * TILE, PAD + wall.tile.1 as f32 * TILE);
        let class = if wall.hits.is_empty() {
            String::new()
        } else {
            let mut stops = vec![(0.0, format!("fill:{}", colors.walls[wall.level as usize]))];
            stops.extend(wall.hits.iter().map(|&(t, l)| (t as f32, format!("fill:{}", colors.walls[l as usize]))));
            css.animate(&format!("w{n}"), &stops);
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

        // Two bullet elements per tank: the player can have two in flight.
        for chan in 0..2 {
            let mut stops = Stops::new();
            let shots: Vec<_> = replay.shots.iter().filter(|s| s.slot == slot && s.chan == chan && s.t1 < last).collect();
            for (n, shot) in shots.iter().enumerate() {
                let (t0, t1) = (shot.t0 as f32, shot.t1 as f32);
                let (from, to) = (translate(shot.from.0, shot.from.1), translate(shot.to.0, shot.to.1));
                // A bullet that ends on the tick the next one is fired does not fade out in between.
                if n == 0 || t0 > shots[n - 1].t1 as f32 {
                    stops.push((t0 - 0.5, format!("opacity:0;{from}")));
                }
                stops.push((t0, format!("opacity:1;{from}")));
                stops.push((t1, format!("opacity:1;{to}")));
                if shots.get(n + 1).is_none_or(|next| next.t0 as f32 > t1) {
                    stops.push((t1 + 0.5, format!("opacity:0;{to}")));
                }
            }
            if !stops.is_empty() {
                css.animate(&format!("bu{slot}_{chan}"), &stops);
                write!(bullets, r#"<g class="a lin bu{slot}_{chan}" opacity="0"><rect x="-1.25" y="-1.25" width="2.5" height="2.5" fill="{color}"/></g>"#).unwrap();
            }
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
            css.animate(&format!("ex{slot}"), &stops);
            write!(explosions, r##"<g class="a lin ex{slot}" opacity="0"><circle r="7" fill="#ff9d2e"/><circle r="3.5" fill="#fff4c2"/></g>"##).unwrap();
        }
    }

    // The star: a four pointed star that blinks until the player drives over it.
    let mut stops = Stops::new();
    for item in replay.items.iter().filter(|i| i.t1 < last) {
        let at = translate(item.at.0, item.at.1);
        stops.push((item.t0 as f32 - 1.0, format!("opacity:0;{at}")));
        stops.push((item.t0 as f32, format!("opacity:1;{at}")));
        stops.push((item.t1 as f32, format!("opacity:1;{at}")));
        stops.push((item.t1 as f32 + 1.0, format!("opacity:0;{at}")));
    }
    // A star dropped on top of another one overlaps its fade, so keep the times in order.
    for n in 1..stops.len() {
        stops[n].0 = stops[n].0.max(stops[n - 1].0);
    }
    let mut star = String::new();
    if !stops.is_empty() {
        css.animate("st", &stops);
        write!(
            star,
            r#"<g class="a hold st" opacity="0"><g class="bk"><circle r="7.5" fill="{0}" opacity=".25"/><polygon points="0,-7 1.8,-1.8 7,0 1.8,1.8 0,7 -1.8,1.8 -7,0 -1.8,-1.8" fill="{0}"/></g></g>"#,
            colors.player
        )
        .unwrap();
    }

    let width = replay.w as f32 * TILE + PAD * 2.0;
    let height = replay.h as f32 * TILE + PAD * 2.0;
    let css = css.text;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" width="{width}" height="{height}" role="img" aria-labelledby="t">
<title id="t">Tanks fighting a Battle City match around a GitHub contribution graph</title>
<style>{css}</style>
{walls}{star}{tanks}{bullets}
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
