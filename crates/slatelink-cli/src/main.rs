use slatelink_core::config::{BindMode, ServerConfig};
use slatelink_core::server::run_server;
use slatelink_core::session::AppState;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let mut cfg = ServerConfig::load_or_default(None);
    let mut auto_approve_local = false;
    let mut print_snapshot = false;
    let args: Vec<String> = std::env::args().collect();

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--port" => {
                let Some(raw) = args.get(i + 1) else {
                    eprintln!("Error: --port requires a numeric value (1..=65535)");
                    std::process::exit(2);
                };
                match raw.parse::<u16>().ok().filter(|&p| p > 0) {
                    Some(val) => {
                        cfg.port = val;
                        i += 1;
                    }
                    None => {
                        eprintln!("Error: invalid --port value '{}' (expected 1..=65535)", raw);
                        std::process::exit(2);
                    }
                }
            }
            "--usb-only" => {
                cfg.bind_mode = BindMode::UsbOnlyLoopback;
            }
            "--auto-approve-local" => {
                auto_approve_local = true;
            }
            "--print-snapshot" => {
                print_snapshot = true;
            }
            other => {
                eprintln!("Error: unknown flag '{}'", other);
                std::process::exit(2);
            }
        }
        i += 1;
    }

    if print_snapshot {
        let state = AppState::new(cfg, auto_approve_local);
        println!(
            "{}",
            serde_json::to_string_pretty(&state.snapshot()).unwrap()
        );
        return;
    }

    let state = AppState::new(cfg, auto_approve_local);
    let snap = state.snapshot();
    println!("SlateLink ready at {}", snap.server_url);
    println!("Host fingerprint: {}", snap.host_fingerprint);
    println!("Virtual display probe: {}", snap.virtual_display_probe.note);
    println!("Audio backend: {}", snap.audio_capability.backend);

    if let Err(e) = run_server(state).await {
        eprintln!("SlateLink server error: {}", e);
        std::process::exit(1);
    }
}
