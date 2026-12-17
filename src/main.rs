mod battle;
mod grid;
mod output;
mod render;

use output::Output;
use std::io::Read;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Every argument is one output spec, see output.rs.
    let outputs: Result<Vec<Output>, String> =
        std::env::args().skip(1).map(|spec| Output::parse(&spec)).collect();
    let outputs = match outputs {
        Ok(outputs) => outputs,
        Err(e) => {
            eprintln!("invalid output: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut json = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut json) {
        eprintln!("cannot read stdin: {e}");
        return ExitCode::FAILURE;
    }
    let grid = match grid::Grid::from_json(&json) {
        Ok(grid) => grid,
        Err(e) => {
            eprintln!("invalid contribution data: {e}");
            return ExitCode::FAILURE;
        }
    };

    // The match changes every 12 hours with the date, and with the data. Light and dark
    // images share the seed, so they show the same match.
    let seed = base_seed(&json);
    if outputs.is_empty() {
        // shortcut: text dump for debugging when no output is requested.
        print!("{grid}");
        let replay = battle::simulate(&grid, seed);
        println!("{}", summary(&replay));
        return ExitCode::SUCCESS;
    }
    for output in &outputs {
        let replay = battle::simulate(&grid, output.seed.unwrap_or(seed));
        eprintln!("{}: {}", output.path, summary(&replay));
        let svg = render::render(&replay, output);
        let path = std::path::Path::new(&output.path);
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::write(path, svg));
        if let Err(e) = written {
            eprintln!("cannot write {}: {e}", output.path);
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn base_seed(json: &str) -> u64 {
    let hash = json.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let half_days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / (12 * 3600));
    hash ^ half_days.wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

fn summary(replay: &battle::Replay) -> String {
    format!(
        "{}s, {} shots, {} wall hits, enemies destroyed {} times, the player {} times, {} stars",
        replay.ticks / 20,
        replay.shots.len(),
        replay.walls.iter().map(|w| w.hits.len()).sum::<usize>(),
        replay.deaths.iter().filter(|d| d.slot != 0).count(),
        replay.deaths.iter().filter(|d| d.slot == 0).count(),
        replay.items.len()
    )
}
