use std::io::Read;
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::time::Duration;

async fn check_fixture() -> Result<(), ()> {
    if std::env::var("SCHEDULED_ENVIRONMENT").as_deref() != Ok("test")
        || std::env::var("SCHEDULED_EXTERNAL_EGRESS_ENABLED").as_deref() != Ok("false")
    {
        return Err(());
    }
    let file = std::env::var_os("SCHEDULED_DATABASE_URL_FILE").ok_or(())?;
    let mut url = String::new();
    std::fs::File::open(file)
        .map_err(|_| ())?
        .take(4097)
        .read_to_string(&mut url)
        .map_err(|_| ())?;
    if url.len() > 4096 {
        return Err(());
    }
    let pool = scheduled_postgres::connect(url.trim(), NonZeroU32::MIN, Duration::from_secs(3))
        .await
        .map_err(|_| ())?;
    match scheduled_postgres::check_bootstrap(&pool).await {
        Ok(true) => Ok(()),
        _ => Err(()),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [option] if option == "--version" => {
            println!("scheduled-api {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        [option] if option == "--help" => {
            println!(
                "Usage: scheduled-api --version | --serve | --enrollment | operator <invite|pair>"
            );
            ExitCode::SUCCESS
        }
        [option] if option == "--check-fixture-readiness" => match check_fixture().await {
            Ok(()) => {
                println!("{{\"core\":\"ready\"}}");
                ExitCode::SUCCESS
            }
            Err(()) => {
                eprintln!("{{\"core\":\"unready\"}}");
                ExitCode::from(3)
            }
        },
        [option] if option == "--serve" => runtime_exit(runtime::serve_gateway().await),
        [option] if option == "--enrollment" => runtime_exit(runtime::serve_enrollment().await),
        [option, rest @ ..] if option == "operator" => match runtime::operator(rest).await {
            Ok(status) => status,
            Err(_) => {
                eprintln!("The operator command could not complete.");
                ExitCode::from(3)
            }
        },
        _ => {
            eprintln!("Use scheduled-api --help for available commands.");
            ExitCode::from(2)
        }
    }
}
mod command_http;
mod enrollment;
mod gateway;
#[cfg(test)]
mod qualification;
mod runtime;

fn runtime_exit(outcome: Result<(), Box<dyn std::error::Error>>) -> ExitCode {
    if outcome.is_err() {
        eprintln!("Required service configuration or dependencies are unavailable.");
        return ExitCode::from(3);
    }
    ExitCode::SUCCESS
}
