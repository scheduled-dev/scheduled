use std::process::ExitCode;

fn main() -> ExitCode {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [option] if option == "--version" => {
            println!("scheduled-connectors {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [option] if option == "--help" => {
            println!("Usage: scheduled-connectors --version | --help");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Use scheduled-connectors --help for available commands.");
            ExitCode::from(2)
        }
    }
}
