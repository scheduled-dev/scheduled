use std::process::ExitCode;

fn main() -> ExitCode {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [option] if option == "--version" => {
            println!("scheduled-connectors {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [option] if option == "--help" => {
            println!("Usage: scheduled-connectors --version | --help | --check-fixture-readiness");
            ExitCode::SUCCESS
        }
        [option] if option == "--check-fixture-readiness" => {
            if std::env::var("SCHEDULED_ENVIRONMENT").as_deref() == Ok("test")
                && std::env::var("SCHEDULED_SYNC_ENABLED").as_deref() == Ok("false")
                && std::env::var("SCHEDULED_EXTERNAL_EGRESS_ENABLED").as_deref() == Ok("false")
            {
                println!("{{\"connectors\":\"disabled\"}}");
                ExitCode::SUCCESS
            } else {
                eprintln!("Fixture connectors must run with synchronization and egress disabled.");
                ExitCode::from(3)
            }
        }
        _ => {
            eprintln!("Use scheduled-connectors --help for available commands.");
            ExitCode::from(2)
        }
    }
}
