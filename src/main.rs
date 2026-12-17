mod grid;
mod output;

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

    if outputs.is_empty() {
        // shortcut: text dump for debugging, until the SVG renderer exists.
        print!("{grid}");
        return ExitCode::SUCCESS;
    }
    eprintln!("the SVG renderer is not implemented yet, see issue #1");
    ExitCode::FAILURE
}
