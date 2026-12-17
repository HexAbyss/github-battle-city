mod grid;
mod output;
mod planner;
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

    let plan = planner::plan(&grid);
    if outputs.is_empty() {
        // shortcut: text dump for debugging when no output is requested.
        print!("{grid}");
        println!("tank starts at {:?}, {} actions", plan.start, plan.actions.len());
        return ExitCode::SUCCESS;
    }
    for output in &outputs {
        let svg = render::render(&grid, &plan, output);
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
