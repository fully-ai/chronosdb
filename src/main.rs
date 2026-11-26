use chronosdb::http::{run_server, AppState};
use chronosdb::security::SecurityManager;
use chronosdb::storage::StorageEngine;
use std::env;

fn main() {
    let host = env::var("CHRONOS_HOST").unwrap_or_else(|_| "0.0.0.0".to_string());
    let port = env::var("CHRONOS_PORT").unwrap_or_else(|_| "8080".to_string());
    let data_dir = env::var("CHRONOS_DATA_DIR").unwrap_or_else(|_| "./data".to_string());
    let api_token = env::var("CHRONOS_API_TOKEN").ok();
    let rate_limit = env::var("CHRONOS_RATE_LIMIT_PER_MIN")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(600);
    let seed_on_empty = env::var("CHRONOS_SEED_DEMO")
        .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
        .unwrap_or(true);

    let storage = StorageEngine::open(&data_dir).unwrap_or_else(|e| {
        eprintln!(
            "WARN: could not open data dir '{}': {}, falling back to in-memory engine",
            data_dir, e
        );
        StorageEngine::new_in_memory()
    });

    if seed_on_empty && storage.stats().total_points == 0 {
        if let Ok(count) = storage.seed_demo_telemetry() {
            println!(
                "ChronosDB: seeded {} initial demo telemetry points across 9 series",
                count
            );
        }
    }

    let security = SecurityManager::new(api_token, rate_limit);
    let state = AppState::new(storage, security);
    let bind_addr = format!("{}:{}", host, port);

    println!("ChronosDB v0.1.0 listening on http://{}", bind_addr);
    if let Err(e) = run_server(&bind_addr, state) {
        eprintln!("Server error: {}", e);
        std::process::exit(1);
    }
}
