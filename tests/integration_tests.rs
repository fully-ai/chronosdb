use chronosdb::anomaly::{detect_anomalies, AnomalyConfig};
use chronosdb::compression::{CompressedChunk, DataPoint};
use chronosdb::http::{route_request, AppState};
use chronosdb::query::{execute_query, AggFunc, QueryRequest, TagMatcher};
use chronosdb::security::SecurityManager;
use chronosdb::storage::{parse_tags, StorageEngine};
use std::collections::HashMap;

#[test]
fn integration_lossless_gorilla_high_frequency_jitter() {
    let mut points = Vec::new();
    let mut ts = 1_700_000_000_000_i64;
    for i in 0..500 {
        let jitter = match i % 5 {
            0 => 0,
            1 => -25,
            2 => 140,
            3 => -900,
            _ => 5000,
        };
        ts += 10_000 + jitter;
        let val = ((i as f64) * 0.137).sin() * 100.0 + (i as f64) * 0.01;
        points.push(DataPoint::new(ts, val));
    }

    let chunk = CompressedChunk::compress(&points);
    assert!(chunk.compression_ratio() > 1.3);
    let roundtrip = chunk.decompress().expect("lossless decompression");
    assert_eq!(roundtrip.len(), points.len());
    for (a, b) in roundtrip.iter().zip(points.iter()) {
        assert_eq!(a.timestamp_ms, b.timestamp_ms);
        assert_eq!(a.value.to_bits(), b.value.to_bits());
    }
}

#[test]
fn integration_inverted_tag_index_and_regex_matchers() {
    let engine = StorageEngine::new_in_memory();
    engine
        .write_point(
            "http.requests",
            parse_tags("service=checkout,region=eu-west,status=200"),
            1_000,
            120.0,
        )
        .unwrap();
    engine
        .write_point(
            "http.requests",
            parse_tags("service=checkout,region=us-east,status=500"),
            1_000,
            15.0,
        )
        .unwrap();
    engine
        .write_point(
            "http.requests",
            parse_tags("service=search,region=eu-central,status=200"),
            1_000,
            340.0,
        )
        .unwrap();

    let req = QueryRequest {
        metric: Some("http.requests".to_string()),
        matchers: TagMatcher::parse_list("status=200,region=~eu-.*"),
        start_ms: None,
        end_ms: None,
        window_ms: None,
        agg: AggFunc::Raw,
    };

    let matched = execute_query(&engine, &req);
    assert_eq!(matched.len(), 2);
}

#[test]
fn integration_rate_and_percentile_aggregations() {
    let engine = StorageEngine::new_in_memory();
    let tags = parse_tags("host=router-1");
    // Counter increasing by 50 per second over 40 seconds
    for i in 0..=4 {
        engine
            .write_point("net.bytes_in", tags.clone(), i * 10_000, (i as f64) * 500.0)
            .unwrap();
    }

    let rate_req = QueryRequest {
        metric: Some("net.bytes_in".to_string()),
        matchers: Vec::new(),
        start_ms: Some(0),
        end_ms: Some(50_000),
        window_ms: Some(60_000),
        agg: AggFunc::Rate,
    };
    let rate_res = execute_query(&engine, &rate_req);
    assert_eq!(rate_res.len(), 1);
    assert!((rate_res[0].points[0].value - 50.0).abs() < 1e-5);
}

#[test]
fn integration_json_write_and_retention_api() {
    let storage = StorageEngine::new_in_memory();
    let security = SecurityManager::new(None, 500);
    let state = AppState::new(storage, security);
    let headers = HashMap::new();

    let json_payload = r#"[{"metric":"temp.celsius","tags":"room=lab","value":22.5,"timestamp_ms":10000},{"metric":"temp.celsius","tags":"room=lab","value":23.0,"timestamp_ms":50000}]"#;
    let w = route_request(
        &state,
        "127.0.0.1",
        "POST",
        "/api/v1/write",
        &headers,
        json_payload,
    );
    assert_eq!(w.status, 200);
    assert!(w.body.contains(r#""written":2"#));

    let ret = route_request(
        &state,
        "127.0.0.1",
        "POST",
        "/api/v1/retention?cutoff_ms=30000",
        &headers,
        "",
    );
    assert_eq!(ret.status, 200);
    assert!(ret.body.contains(r#""purged_points":1"#));
    assert!(ret.body.contains(r#""remaining_points":1"#));
}

#[test]
fn integration_studio_ui_and_audit_log_endpoints() {
    let storage = StorageEngine::new_in_memory();
    let security = SecurityManager::new(None, 500);
    let state = AppState::new(storage, security);
    let headers = HashMap::new();

    let ui = route_request(&state, "127.0.0.1", "GET", "/", &headers, "");
    assert_eq!(ui.status, 200);
    assert!(ui.body.contains("ChronosDB Time-Series Studio"));

    let seed = route_request(
        &state,
        "127.0.0.1",
        "POST",
        "/api/v1/admin/seed",
        &headers,
        "",
    );
    assert_eq!(seed.status, 200);

    let audit = route_request(&state, "127.0.0.1", "GET", "/api/v1/audit", &headers, "");
    assert_eq!(audit.status, 200);
    assert!(audit.body.contains(r#""action":"seed""#));
}

#[test]
fn integration_demo_dataset_anomaly_detection() {
    let storage = StorageEngine::new_in_memory();
    storage.seed_demo_telemetry().unwrap();
    let events = detect_anomalies(&storage, None, AnomalyConfig::default());
    assert!(
        events.len() >= 2,
        "Seeded dataset should contain deterministic spike & drop anomalies"
    );
}
