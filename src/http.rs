//! Multi-threaded HTTP REST API server and request router for ChronosDB.

use crate::anomaly::{detect_anomalies, AnomalyConfig};
use crate::query::{execute_query, parse_window_ms, AggFunc, QueryRequest, TagMatcher};
use crate::security::{current_time_ms, validate_identifier, SecurityManager};
use crate::storage::{parse_tags, StorageEngine, WriteSample};
use crate::web::STUDIO_HTML;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

/// Shared application state across HTTP worker threads.
#[derive(Clone)]
pub struct AppState {
    pub storage: StorageEngine,
    pub security: SecurityManager,
}

impl AppState {
    pub fn new(storage: StorageEngine, security: SecurityManager) -> Self {
        Self { storage, security }
    }
}

/// Structured HTTP response returned by `route_request`.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
}

impl HttpResponse {
    pub fn json(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "application/json; charset=utf-8",
            body,
        }
    }

    pub fn text(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "text/plain; version=0.0.4; charset=utf-8",
            body,
        }
    }

    pub fn html(status: u16, body: String) -> Self {
        Self {
            status,
            content_type: "text/html; charset=utf-8",
            body,
        }
    }
}

/// Start the multi-threaded HTTP server on `bind_addr` (e.g. `0.0.0.0:8080`).
pub fn run_server(bind_addr: &str, state: AppState) -> Result<(), String> {
    let listener =
        TcpListener::bind(bind_addr).map_err(|e| format!("failed to bind {}: {}", bind_addr, e))?;
    for stream in listener.incoming().flatten() {
        let st = state.clone();
        thread::spawn(move || {
            let _ = handle_client(stream, &st);
        });
    }
    Ok(())
}

fn handle_client(mut stream: TcpStream, state: &AppState) -> Result<(), String> {
    let client_ip = stream
        .peer_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".to_string());

    let mut buf = vec![0u8; 65_536];
    let n = stream
        .read(&mut buf)
        .map_err(|e| format!("socket read error: {}", e))?;
    if n == 0 {
        return Ok(());
    }

    let raw_req = String::from_utf8_lossy(&buf[..n]);
    let (head, body_part) = raw_req.split_once("\r\n\r\n").unwrap_or((&raw_req, ""));
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("GET / HTTP/1.1");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let resp = route_request(state, &client_ip, method, target, &headers, body_part);
    let status_text = match resp.status {
        200 => "OK",
        201 => "Created",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        429 => "Too Many Requests",
        _ => "Internal Server Error",
    };

    let wire = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
        resp.status,
        status_text,
        resp.content_type,
        resp.body.len(),
        resp.body
    );
    stream
        .write_all(wire.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("socket write error: {}", e))
}

/// Pure request router callable directly in integration tests or from TCP sockets.
pub fn route_request(
    state: &AppState,
    client_ip: &str,
    method: &str,
    target: &str,
    headers: &HashMap<String, String>,
    body: &str,
) -> HttpResponse {
    if !state.security.check_rate_limit(client_ip) {
        state
            .security
            .record_audit("rate_limit", client_ip, "denied_429");
        return HttpResponse::json(429, r#"{"error":"rate limit exceeded"}"#.to_string());
    }

    let (path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    let params = parse_query_params(query_str);

    // Check API token on mutation routes if auth is enabled
    let is_mutation = method == "POST" || path.starts_with("/api/v1/admin/");
    if is_mutation && state.security.requires_auth() {
        let token = headers
            .get("authorization")
            .or_else(|| headers.get("x-api-key"))
            .or_else(|| params.get("token"));
        if !state.security.verify_token(token.map(|s| s.as_str())) {
            state
                .security
                .record_audit("auth", path, "unauthorized_401");
            return HttpResponse::json(
                401,
                r#"{"error":"unauthorized: valid API token required"}"#.to_string(),
            );
        }
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => HttpResponse::html(200, STUDIO_HTML.to_string()),
        ("GET", "/healthz") => handle_healthz(state),
        ("GET", "/metrics") => handle_metrics(state),
        ("POST", "/api/v1/write") => handle_write(state, body),
        ("GET", "/api/v1/query") => handle_query(state, &params),
        ("GET", "/api/v1/series") => handle_series(state, &params),
        ("GET", "/api/v1/anomalies") => handle_anomalies(state, &params),
        ("POST", "/api/v1/retention") => handle_retention(state, &params, body),
        ("GET", "/api/v1/admin/backup") => handle_backup(state),
        ("POST", "/api/v1/admin/restore") => handle_restore(state, body),
        ("POST", "/api/v1/admin/seed") => handle_seed(state),
        ("GET", "/api/v1/audit") => handle_audit(state),
        _ => HttpResponse::json(404, r#"{"error":"route not found"}"#.to_string()),
    }
}

fn handle_healthz(state: &AppState) -> HttpResponse {
    let st = state.storage.stats();
    HttpResponse::json(
        200,
        format!(
            r#"{{"status":"ok","engine":"chronosdb","version":"0.1.0","total_series":{},"total_points":{},"overall_compression_ratio":{:.2},"overall_space_savings_pct":{:.1},"wal_corrupt_frames":{}}}"#,
            st.total_series,
            st.total_points,
            st.overall_compression_ratio,
            st.overall_space_savings_pct,
            st.wal_corrupt_frames
        ),
    )
}

fn handle_metrics(state: &AppState) -> HttpResponse {
    let st = state.storage.stats();
    let body = format!(
        "# HELP chronosdb_series_total Total number of active time series\n\
         # TYPE chronosdb_series_total gauge\n\
         chronosdb_series_total {}\n\
         # HELP chronosdb_points_total Total number of stored time-series samples\n\
         # TYPE chronosdb_points_total gauge\n\
         chronosdb_points_total {}\n\
         # HELP chronosdb_raw_bytes_total Uncompressed byte size of all points\n\
         # TYPE chronosdb_raw_bytes_total gauge\n\
         chronosdb_raw_bytes_total {}\n\
         # HELP chronosdb_compressed_bytes_total Gorilla-compressed byte size of all chunks\n\
         # TYPE chronosdb_compressed_bytes_total gauge\n\
         chronosdb_compressed_bytes_total {}\n\
         # HELP chronosdb_compression_ratio Ratio of raw bytes to Gorilla-compressed bytes\n\
         # TYPE chronosdb_compression_ratio gauge\n\
         chronosdb_compression_ratio {:.4}\n\
         # HELP chronosdb_writes_total Total ingested data points\n\
         # TYPE chronosdb_writes_total counter\n\
         chronosdb_writes_total {}\n\
         # HELP chronosdb_queries_total Total executed time-series queries\n\
         # TYPE chronosdb_queries_total counter\n\
         chronosdb_queries_total {}\n\
         # HELP chronosdb_wal_corrupt_frames_total Corrupt WAL frames rejected by CRC32\n\
         # TYPE chronosdb_wal_corrupt_frames_total counter\n\
         chronosdb_wal_corrupt_frames_total {}\n",
        st.total_series,
        st.total_points,
        st.total_raw_bytes,
        st.total_compressed_bytes,
        st.overall_compression_ratio,
        st.writes_total,
        st.queries_total,
        st.wal_corrupt_frames
    );
    HttpResponse::text(200, body)
}

fn handle_write(state: &AppState, body: &str) -> HttpResponse {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return HttpResponse::json(400, r#"{"error":"empty write payload"}"#.to_string());
    }

    let samples = match parse_write_payload(trimmed) {
        Ok(s) => s,
        Err(e) => {
            return HttpResponse::json(400, format!(r#"{{"error":"{}"}}"#, escape_json(&e)));
        }
    };

    for s in &samples {
        if let Err(e) = validate_identifier(&s.metric) {
            return HttpResponse::json(400, format!(r#"{{"error":"{}"}}"#, escape_json(&e)));
        }
    }

    match state.storage.write_batch(samples) {
        Ok(written) => {
            state
                .security
                .record_audit("write", &format!("ingested {} points", written), "ok");
            let st = state.storage.stats();
            HttpResponse::json(
                200,
                format!(
                    r#"{{"status":"ok","written":{},"total_points":{},"overall_compression_ratio":{:.2}}}"#,
                    written, st.total_points, st.overall_compression_ratio
                ),
            )
        }
        Err(e) => HttpResponse::json(500, format!(r#"{{"error":"{}"}}"#, escape_json(&e))),
    }
}

fn parse_write_payload(body: &str) -> Result<Vec<WriteSample>, String> {
    if body.starts_with('{') || body.starts_with('[') {
        return parse_json_write(body);
    }

    // Line protocol:
    // Format A: `metric k1=v1,k2=v2 value [timestamp_ms]`
    // Format B: `metric{k1="v1",k2="v2"} value [timestamp_ms]`
    // Format C: `metric value [timestamp_ms]`
    let now_ms = current_time_ms();
    let mut out = Vec::new();
    for line in body.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(brace_start) = l.find('{') {
            let brace_end = l
                .find('}')
                .ok_or_else(|| "unclosed '{' in line protocol".to_string())?;
            let metric = l[..brace_start].trim();
            let tags_str = &l[brace_start + 1..brace_end];
            let rest = l[brace_end + 1..].trim();
            let mut toks = rest.split_whitespace();
            let val_str = toks.next().ok_or("missing value in line protocol")?;
            let value = val_str
                .parse::<f64>()
                .map_err(|_| format!("invalid float value '{}'", val_str))?;
            let timestamp_ms = toks
                .next()
                .and_then(|t| t.parse::<i64>().ok())
                .unwrap_or(now_ms);
            out.push(WriteSample {
                metric: metric.to_string(),
                tags: parse_tags(tags_str),
                timestamp_ms,
                value,
            });
        } else {
            let toks: Vec<&str> = l.split_whitespace().collect();
            if toks.len() < 2 {
                return Err(format!("invalid line protocol: '{}'", l));
            }
            let metric = toks[0];
            if toks[1].contains('=') {
                if toks.len() < 3 {
                    return Err(format!("missing value after tags in '{}'", l));
                }
                let tags = parse_tags(toks[1]);
                let value = toks[2]
                    .parse::<f64>()
                    .map_err(|_| format!("invalid float value '{}'", toks[2]))?;
                let timestamp_ms = toks
                    .get(3)
                    .and_then(|t| t.parse::<i64>().ok())
                    .unwrap_or(now_ms);
                out.push(WriteSample {
                    metric: metric.to_string(),
                    tags,
                    timestamp_ms,
                    value,
                });
            } else {
                let value = toks[1]
                    .parse::<f64>()
                    .map_err(|_| format!("invalid float value '{}'", toks[1]))?;
                let timestamp_ms = toks
                    .get(2)
                    .and_then(|t| t.parse::<i64>().ok())
                    .unwrap_or(now_ms);
                out.push(WriteSample {
                    metric: metric.to_string(),
                    tags: BTreeMap::new(),
                    timestamp_ms,
                    value,
                });
            }
        }
    }
    if out.is_empty() {
        return Err("no valid samples found in payload".to_string());
    }
    Ok(out)
}

fn parse_json_write(body: &str) -> Result<Vec<WriteSample>, String> {
    let trimmed = body.trim().trim_start_matches('[').trim_end_matches(']');
    let mut out = Vec::new();
    for obj_raw in trimmed.split("},{") {
        let metric = extract_json_str(obj_raw, "metric")
            .ok_or_else(|| "missing 'metric' field in JSON".to_string())?;
        let value = extract_json_num(obj_raw, "value")
            .ok_or_else(|| "missing numeric 'value' field in JSON".to_string())?;
        let timestamp_ms = extract_json_num(obj_raw, "timestamp_ms")
            .or_else(|| extract_json_num(obj_raw, "timestamp"))
            .map(|v| v as i64)
            .unwrap_or_else(current_time_ms);
        let tags_raw = extract_json_str(obj_raw, "tags").unwrap_or_default();
        let tags = parse_tags(&tags_raw);
        out.push(WriteSample {
            metric,
            tags,
            timestamp_ms,
            value,
        });
    }
    Ok(out)
}

fn handle_query(state: &AppState, params: &HashMap<String, String>) -> HttpResponse {
    let metric = params.get("metric").cloned().filter(|s| !s.is_empty());
    let matchers = params
        .get("tags")
        .map(|t| TagMatcher::parse_list(t))
        .unwrap_or_default();
    let start_ms = params.get("start").and_then(|s| s.parse::<i64>().ok());
    let end_ms = params.get("end").and_then(|s| s.parse::<i64>().ok());
    let window_ms = params.get("window").and_then(|w| parse_window_ms(w));
    let agg = params
        .get("agg")
        .map(|a| AggFunc::parse(a))
        .unwrap_or(AggFunc::Raw);

    let req = QueryRequest {
        metric,
        matchers,
        start_ms,
        end_ms,
        window_ms,
        agg,
    };

    let results = execute_query(&state.storage, &req);
    let mut series_json = Vec::with_capacity(results.len());
    for r in results {
        let pts_json: Vec<String> = r
            .points
            .iter()
            .map(|p| format!(r#"[{},{:.4}]"#, p.timestamp_ms, p.value))
            .collect();
        let tags_json = format_tags_json(&r.tags);
        series_json.push(format!(
            r#"{{"series_key":"{}","metric":"{}","tags":{},"raw_point_count":{},"min":{:.4},"max":{:.4},"avg":{:.4},"p50":{:.4},"p95":{:.4},"p99":{:.4},"compression_ratio":{:.2},"space_savings_pct":{:.1},"points":[{}]}}"#,
            escape_json(&r.series_key),
            escape_json(&r.metric),
            tags_json,
            r.raw_point_count,
            r.min,
            r.max,
            r.avg,
            r.p50,
            r.p95,
            r.p99,
            r.compression_ratio,
            r.space_savings_pct,
            pts_json.join(",")
        ));
    }

    HttpResponse::json(
        200,
        format!(
            r#"{{"agg":"{}","window_ms":{},"series_count":{},"series":[{}]}}"#,
            agg.as_str(),
            window_ms
                .map(|w| w.to_string())
                .unwrap_or_else(|| "null".to_string()),
            series_json.len(),
            series_json.join(",")
        ),
    )
}

fn handle_series(state: &AppState, params: &HashMap<String, String>) -> HttpResponse {
    let filter = params.get("metric").map(|s| s.as_str());
    let list = state.storage.list_series(filter);
    let st = state.storage.stats();

    let items: Vec<String> = list
        .iter()
        .map(|s| {
            format!(
                r#"{{"series_key":"{}","metric":"{}","tags":{},"point_count":{},"min_ts":{},"max_ts":{},"last_value":{:.4},"raw_bytes":{},"compressed_bytes":{},"compression_ratio":{:.2},"space_savings_pct":{:.1},"bits_per_point":{:.2}}}"#,
                escape_json(&s.series_key),
                escape_json(&s.metric),
                format_tags_json(&s.tags),
                s.point_count,
                s.min_ts,
                s.max_ts,
                s.last_value,
                s.raw_bytes,
                s.compressed_bytes,
                s.compression_ratio,
                s.space_savings_pct,
                s.bits_per_point
            )
        })
        .collect();

    HttpResponse::json(
        200,
        format!(
            r#"{{"total_series":{},"total_points":{},"total_raw_bytes":{},"total_compressed_bytes":{},"overall_compression_ratio":{:.2},"overall_space_savings_pct":{:.1},"series":[{}]}}"#,
            st.total_series,
            st.total_points,
            st.total_raw_bytes,
            st.total_compressed_bytes,
            st.overall_compression_ratio,
            st.overall_space_savings_pct,
            items.join(",")
        ),
    )
}

fn handle_anomalies(state: &AppState, params: &HashMap<String, String>) -> HttpResponse {
    let metric = params.get("metric").map(|s| s.as_str());
    let z_threshold = params
        .get("threshold")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(2.2);
    let ewma_alpha = params
        .get("alpha")
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.3);

    let events = detect_anomalies(
        &state.storage,
        metric,
        AnomalyConfig {
            z_threshold,
            ewma_alpha,
        },
    );

    let items: Vec<String> = events
        .iter()
        .map(|e| {
            format!(
                r#"{{"series_key":"{}","metric":"{}","tags":{},"timestamp_ms":{},"value":{:.4},"expected_ewma":{:.4},"z_score":{:.2},"kind":"{}","severity":"{}"}}"#,
                escape_json(&e.series_key),
                escape_json(&e.metric),
                format_tags_json(&e.tags),
                e.timestamp_ms,
                e.value,
                e.expected_ewma,
                e.z_score,
                e.kind,
                e.severity
            )
        })
        .collect();

    HttpResponse::json(
        200,
        format!(
            r#"{{"threshold":{:.2},"alpha":{:.2},"anomaly_count":{},"anomalies":[{}]}}"#,
            z_threshold,
            ewma_alpha,
            items.len(),
            items.join(",")
        ),
    )
}

fn handle_retention(
    state: &AppState,
    params: &HashMap<String, String>,
    body: &str,
) -> HttpResponse {
    let cutoff_ms = params
        .get("cutoff_ms")
        .and_then(|s| s.parse::<i64>().ok())
        .or_else(|| extract_json_num(body, "cutoff_ms").map(|v| v as i64))
        .or_else(|| {
            let max_age = params
                .get("max_age_ms")
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| extract_json_num(body, "max_age_ms").map(|v| v as i64))
                .or_else(|| {
                    params
                        .get("window")
                        .and_then(|w| parse_window_ms(w))
                        .or_else(|| {
                            extract_json_str(body, "window").and_then(|w| parse_window_ms(&w))
                        })
                })?;
            Some(current_time_ms() - max_age)
        });

    let cutoff = match cutoff_ms {
        Some(c) => c,
        None => {
            return HttpResponse::json(
                400,
                r#"{"error":"specify cutoff_ms, max_age_ms, or window"}"#.to_string(),
            )
        }
    };

    match state.storage.enforce_retention(cutoff) {
        Ok(purged) => {
            state.security.record_audit(
                "retention",
                &format!("cutoff_ms={} purged={}", cutoff, purged),
                "ok",
            );
            HttpResponse::json(
                200,
                format!(
                    r#"{{"status":"ok","cutoff_ms":{},"purged_points":{},"remaining_points":{}}}"#,
                    cutoff,
                    purged,
                    state.storage.stats().total_points
                ),
            )
        }
        Err(e) => HttpResponse::json(500, format!(r#"{{"error":"{}"}}"#, escape_json(&e))),
    }
}

fn handle_backup(state: &AppState) -> HttpResponse {
    match state.storage.export_snapshot() {
        Ok(snap) => {
            state
                .security
                .record_audit("backup", "exported atomic snapshot", "ok");
            HttpResponse::text(200, snap)
        }
        Err(e) => HttpResponse::json(500, format!(r#"{{"error":"{}"}}"#, escape_json(&e))),
    }
}

fn handle_restore(state: &AppState, body: &str) -> HttpResponse {
    let snap = if body.trim_start().starts_with('{') {
        extract_json_str(body, "snapshot").unwrap_or_else(|| body.to_string())
    } else {
        body.to_string()
    };

    match state.storage.restore_snapshot(&snap, true) {
        Ok(restored) => {
            state.security.record_audit(
                "restore",
                &format!("restored {} points from snapshot", restored),
                "ok",
            );
            HttpResponse::json(
                200,
                format!(r#"{{"status":"ok","restored_points":{}}}"#, restored),
            )
        }
        Err(e) => HttpResponse::json(400, format!(r#"{{"error":"{}"}}"#, escape_json(&e))),
    }
}

fn handle_seed(state: &AppState) -> HttpResponse {
    match state.storage.seed_demo_telemetry() {
        Ok(seeded) => {
            state.security.record_audit(
                "seed",
                &format!("seeded {} telemetry points", seeded),
                "ok",
            );
            HttpResponse::json(
                200,
                format!(r#"{{"status":"ok","seeded_points":{}}}"#, seeded),
            )
        }
        Err(e) => HttpResponse::json(500, format!(r#"{{"error":"{}"}}"#, escape_json(&e))),
    }
}

fn handle_audit(state: &AppState) -> HttpResponse {
    let entries = state.security.list_audit();
    let items: Vec<String> = entries
        .iter()
        .map(|e| {
            format!(
                r#"{{"timestamp_ms":{},"action":"{}","detail":"{}","status":"{}"}}"#,
                e.timestamp_ms,
                escape_json(&e.action),
                escape_json(&e.detail),
                escape_json(&e.status)
            )
        })
        .collect();
    HttpResponse::json(200, format!(r#"{{"audit":[{}]}}"#, items.join(",")))
}

fn format_tags_json(tags: &BTreeMap<String, String>) -> String {
    let pairs: Vec<String> = tags
        .iter()
        .map(|(k, v)| format!(r#""{}":"{}""#, escape_json(k), escape_json(v)))
        .collect();
    format!("{{{}}}", pairs.join(","))
}

pub fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

fn parse_query_params(q: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(url_decode(k), url_decode(v));
        } else {
            map.insert(url_decode(pair), String::new());
        }
    }
    map
}

fn url_decode(s: &str) -> String {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'+' {
            bytes.push(b' ');
            i += 1;
        } else if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(hex_str) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex_str, 16) {
                    bytes.push(b);
                    i += 3;
                    continue;
                }
            }
            bytes.push(raw[i]);
            i += 1;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn extract_json_str(json: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{}\"", key);
    let idx = json.find(&pattern)?;
    let after_key = &json[idx + pattern.len()..];
    let colon = after_key.find(':')?;
    let rest = after_key[colon + 1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = rest[1..].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            }
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

fn extract_json_num(json: &str, key: &str) -> Option<f64> {
    let pattern = format!("\"{}\"", key);
    let idx = json.find(&pattern)?;
    let after_key = &json[idx + pattern.len()..];
    let colon = after_key.find(':')?;
    let rest = after_key[colon + 1..].trim_start();
    let rest = rest.trim_start_matches('"');
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-' && c != 'e' && c != 'E')
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> AppState {
        let storage = StorageEngine::new_in_memory();
        let security = SecurityManager::new(None, 1000);
        AppState::new(storage, security)
    }

    #[test]
    fn test_http_write_query_and_series_endpoints() {
        let state = test_state();
        let headers = HashMap::new();

        let write_body = "cpu.usage host=node-01,env=prod 72.5 1700000000000\n\
                          cpu.usage host=node-01,env=prod 78.5 1700000010000";
        let resp = route_request(
            &state,
            "127.0.0.1",
            "POST",
            "/api/v1/write",
            &headers,
            write_body,
        );
        assert_eq!(resp.status, 200);
        assert!(resp.body.contains(r#""written":2"#));

        let q_resp = route_request(
            &state,
            "127.0.0.1",
            "GET",
            "/api/v1/query?metric=cpu.usage&tags=env%3Dprod&agg=avg&window=1m",
            &headers,
            "",
        );
        assert_eq!(q_resp.status, 200);
        assert!(q_resp.body.contains("75.5000"));

        let s_resp = route_request(&state, "127.0.0.1", "GET", "/api/v1/series", &headers, "");
        assert_eq!(s_resp.status, 200);
        assert!(s_resp.body.contains("compression_ratio"));
    }

    #[test]
    fn test_http_health_metrics_backup_and_restore() {
        let state = test_state();
        let headers = HashMap::new();
        state.storage.seed_demo_telemetry().unwrap();

        let health = route_request(&state, "127.0.0.1", "GET", "/healthz", &headers, "");
        assert_eq!(health.status, 200);
        assert!(health.body.contains(r#""status":"ok""#));

        let metrics = route_request(&state, "127.0.0.1", "GET", "/metrics", &headers, "");
        assert_eq!(metrics.status, 200);
        assert!(metrics.body.contains("chronosdb_compression_ratio"));

        let anomalies = route_request(
            &state,
            "127.0.0.1",
            "GET",
            "/api/v1/anomalies?metric=cpu.usage&threshold=2.2",
            &headers,
            "",
        );
        assert_eq!(anomalies.status, 200);
        assert!(anomalies.body.contains(r#""kind":"spike""#));

        let backup = route_request(
            &state,
            "127.0.0.1",
            "GET",
            "/api/v1/admin/backup",
            &headers,
            "",
        );
        assert_eq!(backup.status, 200);
        assert!(backup.body.starts_with("# CHRONOSDB SNAPSHOT v1"));

        let restore = route_request(
            &state,
            "127.0.0.1",
            "POST",
            "/api/v1/admin/restore",
            &headers,
            &backup.body,
        );
        assert_eq!(restore.status, 200);
    }

    #[test]
    fn test_http_auth_enforcement() {
        let storage = StorageEngine::new_in_memory();
        let security = SecurityManager::new(Some("top-secret".to_string()), 100);
        let state = AppState::new(storage, security);
        let mut headers = HashMap::new();

        let unauth = route_request(
            &state,
            "127.0.0.1",
            "POST",
            "/api/v1/write",
            &headers,
            "cpu.usage 50.0",
        );
        assert_eq!(unauth.status, 401);

        headers.insert("authorization".to_string(), "Bearer top-secret".to_string());
        let authed = route_request(
            &state,
            "127.0.0.1",
            "POST",
            "/api/v1/write",
            &headers,
            "cpu.usage 50.0",
        );
        assert_eq!(authed.status, 200);
    }
}
