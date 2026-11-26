//! Time-series query and rollup aggregation engine supporting label matchers (`=`, `!=`, `=~`)
//! and window aggregations (`raw`, `avg`, `min`, `max`, `sum`, `count`, `rate`, `p50`, `p95`, `p99`).

use crate::compression::DataPoint;
use crate::storage::{StorageEngine, TimeSeriesEntry};
use std::collections::BTreeMap;

/// Comparison operator for label/tag filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchOp {
    /// Exact equality (`key=value`)
    Eq,
    /// Inequality (`key!=value`)
    NotEq,
    /// Pattern / regex-like match (`key=~p1|p2` or `*` wildcards)
    RegexLike,
}

/// A single tag filter clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagMatcher {
    pub key: String,
    pub op: MatchOp,
    pub value: String,
}

impl TagMatcher {
    /// Parse a comma-separated matcher expression like `host=node-01,env!=dev,region=~eu.*|us.*`.
    pub fn parse_list(expr: &str) -> Vec<Self> {
        let mut out = Vec::new();
        for raw in expr.split(',') {
            let clause = raw.trim();
            if clause.is_empty() {
                continue;
            }
            if let Some((k, v)) = clause.split_once("=~") {
                out.push(Self {
                    key: k.trim().to_string(),
                    op: MatchOp::RegexLike,
                    value: trim_quotes(v),
                });
            } else if let Some((k, v)) = clause.split_once("!=") {
                out.push(Self {
                    key: k.trim().to_string(),
                    op: MatchOp::NotEq,
                    value: trim_quotes(v),
                });
            } else if let Some((k, v)) = clause.split_once('=') {
                out.push(Self {
                    key: k.trim().to_string(),
                    op: MatchOp::Eq,
                    value: trim_quotes(v),
                });
            }
        }
        out
    }

    /// Evaluate whether this matcher matches a series tag map.
    pub fn matches(&self, tags: &BTreeMap<String, String>) -> bool {
        let actual = tags.get(&self.key).map(|s| s.as_str()).unwrap_or("");
        match self.op {
            MatchOp::Eq => actual == self.value,
            MatchOp::NotEq => actual != self.value,
            MatchOp::RegexLike => pattern_match(&self.value, actual),
        }
    }
}

fn trim_quotes(s: &str) -> String {
    s.trim().trim_matches('"').trim_matches('\'').to_string()
}

/// Lightweight pattern matcher supporting `|` alternations, `.*` / `*` wildcards, `^` and `$` anchors.
fn pattern_match(pattern: &str, text: &str) -> bool {
    for alt in pattern.split('|') {
        let alt = alt.trim();
        if alt == "*" || alt == ".*" {
            return true;
        }
        let cleaned = alt.replace(".*", "*");
        if glob_match(&cleaned, text) {
            return true;
        }
    }
    false
}

fn glob_match(pat: &str, text: &str) -> bool {
    let pat = pat.trim_start_matches('^').trim_end_matches('$');
    if !pat.contains('*') {
        return text.contains(pat);
    }
    let parts: Vec<&str> = pat.split('*').collect();
    let mut pos = 0usize;
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if idx == 0 && !pat.starts_with('*') {
            if !text.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if let Some(found) = text[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    if !pat.ends_with('*') {
        if let Some(last) = parts.last() {
            if !last.is_empty() && !text.ends_with(last) {
                return false;
            }
        }
    }
    true
}

/// Downsampling / rollup aggregation function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggFunc {
    Raw,
    Avg,
    Min,
    Max,
    Sum,
    Count,
    Rate,
    P50,
    P95,
    P99,
}

impl AggFunc {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "avg" | "mean" => Self::Avg,
            "min" => Self::Min,
            "max" => Self::Max,
            "sum" => Self::Sum,
            "count" => Self::Count,
            "rate" => Self::Rate,
            "p50" | "median" => Self::P50,
            "p95" => Self::P95,
            "p99" => Self::P99,
            _ => Self::Raw,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Avg => "avg",
            Self::Min => "min",
            Self::Max => "max",
            Self::Sum => "sum",
            Self::Count => "count",
            Self::Rate => "rate",
            Self::P50 => "p50",
            Self::P95 => "p95",
            Self::P99 => "p99",
        }
    }
}

/// Parse human duration strings such as `10s`, `30s`, `1m`, `5m`, `1h`, `1d`, or raw milliseconds.
pub fn parse_window_ms(s: &str) -> Option<i64> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "0" || trimmed.eq_ignore_ascii_case("raw") {
        return None;
    }
    if let Some(num) = trimmed.strip_suffix("ms") {
        return num.trim().parse::<i64>().ok().filter(|&v| v > 0);
    }
    if let Some(num) = trimmed.strip_suffix('s') {
        return num
            .trim()
            .parse::<i64>()
            .ok()
            .map(|v| v * 1_000)
            .filter(|&v| v > 0);
    }
    if let Some(num) = trimmed.strip_suffix('m') {
        return num
            .trim()
            .parse::<i64>()
            .ok()
            .map(|v| v * 60_000)
            .filter(|&v| v > 0);
    }
    if let Some(num) = trimmed.strip_suffix('h') {
        return num
            .trim()
            .parse::<i64>()
            .ok()
            .map(|v| v * 3_600_000)
            .filter(|&v| v > 0);
    }
    if let Some(num) = trimmed.strip_suffix('d') {
        return num
            .trim()
            .parse::<i64>()
            .ok()
            .map(|v| v * 86_400_000)
            .filter(|&v| v > 0);
    }
    trimmed.parse::<i64>().ok().filter(|&v| v > 0)
}

/// Structured query request.
#[derive(Debug, Clone)]
pub struct QueryRequest {
    pub metric: Option<String>,
    pub matchers: Vec<TagMatcher>,
    pub start_ms: Option<i64>,
    pub end_ms: Option<i64>,
    pub window_ms: Option<i64>,
    pub agg: AggFunc,
}

/// Summary statistics for a queried series over the selected time range.
#[derive(Debug, Clone)]
pub struct SeriesQueryResult {
    pub series_key: String,
    pub metric: String,
    pub tags: BTreeMap<String, String>,
    pub points: Vec<DataPoint>,
    pub raw_point_count: usize,
    pub min: f64,
    pub max: f64,
    pub avg: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub compression_ratio: f64,
    pub space_savings_pct: f64,
}

/// Execute a time-series query with inverted tag index acceleration and window downsampling.
pub fn execute_query(engine: &StorageEngine, req: &QueryRequest) -> Vec<SeriesQueryResult> {
    engine.record_query();

    // Extract exact equality matchers to accelerate lookup via the inverted tag index
    let exact_tags: Vec<(String, String)> = req
        .matchers
        .iter()
        .filter(|m| m.op == MatchOp::Eq)
        .map(|m| (m.key.clone(), m.value.clone()))
        .collect();

    let candidates: Vec<TimeSeriesEntry> =
        engine.matching_entries(req.metric.as_deref(), &exact_tags);

    let start_ms = req.start_ms.unwrap_or(i64::MIN);
    let end_ms = req.end_ms.unwrap_or(i64::MAX);

    let mut results = Vec::new();
    for entry in candidates {
        if let Some(ref m) = req.metric {
            if !m.is_empty() && m != "*" && entry.metric != *m {
                continue;
            }
        }
        if !req
            .matchers
            .iter()
            .all(|matcher| matcher.matches(&entry.tags))
        {
            continue;
        }

        let filtered: Vec<DataPoint> = entry
            .points
            .iter()
            .copied()
            .filter(|p| p.timestamp_ms >= start_ms && p.timestamp_ms <= end_ms)
            .collect();

        if filtered.is_empty() {
            continue;
        }

        let raw_point_count = filtered.len();
        let raw_values: Vec<f64> = filtered.iter().map(|p| p.value).collect();
        let (min, max, avg, p50, p95, p99) = compute_summary_stats(&raw_values);

        let points = match (req.window_ms, req.agg) {
            (Some(win_ms), agg) if win_ms > 0 && agg != AggFunc::Raw => {
                downsample_points(&filtered, win_ms, agg)
            }
            (_, AggFunc::Raw) => filtered,
            (None, agg) => {
                // Single bucket over the entire range
                let ts = filtered.first().map(|p| p.timestamp_ms).unwrap_or(0);
                let val = aggregate_bucket(&filtered, agg);
                vec![DataPoint::new(ts, val)]
            }
            _ => filtered,
        };

        results.push(SeriesQueryResult {
            series_key: entry.series_key,
            metric: entry.metric,
            tags: entry.tags,
            points,
            raw_point_count,
            min,
            max,
            avg,
            p50,
            p95,
            p99,
            compression_ratio: entry.chunk.compression_ratio(),
            space_savings_pct: entry.chunk.space_savings_pct(),
        });
    }

    results
}

fn downsample_points(points: &[DataPoint], window_ms: i64, agg: AggFunc) -> Vec<DataPoint> {
    let mut buckets: BTreeMap<i64, Vec<DataPoint>> = BTreeMap::new();
    for &pt in points {
        let bucket_ts = (pt.timestamp_ms / window_ms) * window_ms;
        buckets.entry(bucket_ts).or_default().push(pt);
    }

    let mut out = Vec::with_capacity(buckets.len());
    for (bucket_ts, bucket_pts) in buckets {
        let val = aggregate_bucket(&bucket_pts, agg);
        out.push(DataPoint::new(bucket_ts, val));
    }
    out
}

fn aggregate_bucket(points: &[DataPoint], agg: AggFunc) -> f64 {
    if points.is_empty() {
        return 0.0;
    }
    match agg {
        AggFunc::Raw => points.last().unwrap().value,
        AggFunc::Count => points.len() as f64,
        AggFunc::Sum => points.iter().map(|p| p.value).sum(),
        AggFunc::Avg => points.iter().map(|p| p.value).sum::<f64>() / (points.len() as f64),
        AggFunc::Min => points.iter().map(|p| p.value).fold(f64::INFINITY, f64::min),
        AggFunc::Max => points
            .iter()
            .map(|p| p.value)
            .fold(f64::NEG_INFINITY, f64::max),
        AggFunc::Rate => {
            if points.len() < 2 {
                0.0
            } else {
                let first = points.first().unwrap();
                let last = points.last().unwrap();
                let dt_sec = ((last.timestamp_ms - first.timestamp_ms) as f64) / 1000.0;
                if dt_sec <= 0.0 {
                    0.0
                } else {
                    (last.value - first.value) / dt_sec
                }
            }
        }
        AggFunc::P50 => percentile_of_points(points, 0.50),
        AggFunc::P95 => percentile_of_points(points, 0.95),
        AggFunc::P99 => percentile_of_points(points, 0.99),
    }
}

fn percentile_of_points(points: &[DataPoint], q: f64) -> f64 {
    let mut vals: Vec<f64> = points.iter().map(|p| p.value).collect();
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    percentile_sorted(&vals, q)
}

pub fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let clamped = q.clamp(0.0, 1.0);
    let pos = clamped * ((sorted.len() - 1) as f64);
    let lower = pos.floor() as usize;
    let upper = pos.ceil() as usize;
    if lower == upper {
        sorted[lower]
    } else {
        let weight = pos - (lower as f64);
        sorted[lower] * (1.0 - weight) + sorted[upper] * weight
    }
}

fn compute_summary_stats(values: &[f64]) -> (f64, f64, f64, f64, f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let min = *sorted.first().unwrap();
    let max = *sorted.last().unwrap();
    let sum: f64 = sorted.iter().sum();
    let avg = sum / (sorted.len() as f64);
    let p50 = percentile_sorted(&sorted, 0.50);
    let p95 = percentile_sorted(&sorted, 0.95);
    let p99 = percentile_sorted(&sorted, 0.99);
    (min, max, avg, p50, p95, p99)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::parse_tags;

    #[test]
    fn test_tag_matchers_and_downsampling_rollups() {
        let engine = StorageEngine::new_in_memory();
        let t1 = parse_tags("host=node-1,env=prod");
        let t2 = parse_tags("host=node-2,env=dev");

        for i in 0..6 {
            engine
                .write_point(
                    "cpu.usage",
                    t1.clone(),
                    60_000 + i * 10_000,
                    (i as f64) * 10.0,
                )
                .unwrap();
            engine
                .write_point("cpu.usage", t2.clone(), 60_000 + i * 10_000, 99.0)
                .unwrap();
        }

        let req = QueryRequest {
            metric: Some("cpu.usage".to_string()),
            matchers: TagMatcher::parse_list("env=prod,host=~node-.*"),
            start_ms: Some(60_000),
            end_ms: Some(120_000),
            window_ms: Some(30_000),
            agg: AggFunc::Avg,
        };

        let res = execute_query(&engine, &req);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].points.len(), 2);
        // Bucket 1: 0, 10, 20 -> avg 10.0
        assert!((res[0].points[0].value - 10.0).abs() < 1e-6);
        // Bucket 2: 30, 40, 50 -> avg 40.0
        assert!((res[0].points[1].value - 40.0).abs() < 1e-6);
    }

    #[test]
    fn test_percentiles_and_window_parsing() {
        assert_eq!(parse_window_ms("10s"), Some(10_000));
        assert_eq!(parse_window_ms("5m"), Some(300_000));
        assert_eq!(parse_window_ms("1h"), Some(3_600_000));

        let sorted = vec![10.0, 20.0, 30.0, 40.0, 100.0];
        assert!((percentile_sorted(&sorted, 0.50) - 30.0).abs() < 1e-6);
        assert!(percentile_sorted(&sorted, 0.95) > 80.0);
    }
}
