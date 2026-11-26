//! Statistical Z-Score and EWMA (Exponentially Weighted Moving Average) anomaly detection engine.

use crate::storage::StorageEngine;
use std::collections::BTreeMap;

/// Detected anomaly event across a time-series window.
#[derive(Debug, Clone)]
pub struct AnomalyEvent {
    pub series_key: String,
    pub metric: String,
    pub tags: BTreeMap<String, String>,
    pub timestamp_ms: i64,
    pub value: f64,
    pub expected_ewma: f64,
    pub z_score: f64,
    pub kind: &'static str,     // "spike" | "drop"
    pub severity: &'static str, // "warning" | "critical"
}

/// Configuration for Z-Score + EWMA anomaly scans.
#[derive(Debug, Clone, Copy)]
pub struct AnomalyConfig {
    /// Z-score threshold above which a point is flagged (default: `2.5`).
    pub z_threshold: f64,
    /// EWMA smoothing factor in `(0.0, 1.0)` (default: `0.3`).
    pub ewma_alpha: f64,
}

impl Default for AnomalyConfig {
    fn default() -> Self {
        Self {
            z_threshold: 2.5,
            ewma_alpha: 0.3,
        }
    }
}

/// Scan time-series in the storage engine for spikes and drops using combined Z-Score and EWMA deviation.
pub fn detect_anomalies(
    engine: &StorageEngine,
    metric_filter: Option<&str>,
    cfg: AnomalyConfig,
) -> Vec<AnomalyEvent> {
    let entries = engine.matching_entries(metric_filter, &[]);
    let mut events = Vec::new();
    let alpha = cfg.ewma_alpha.clamp(0.05, 0.95);
    let threshold = cfg.z_threshold.max(1.0);

    for entry in entries {
        if let Some(m) = metric_filter {
            if !m.is_empty() && m != "*" && entry.metric != m {
                continue;
            }
        }
        if entry.points.len() < 5 {
            continue;
        }

        let n = entry.points.len() as f64;
        let mean = entry.points.iter().map(|p| p.value).sum::<f64>() / n;
        let variance = entry
            .points
            .iter()
            .map(|p| {
                let d = p.value - mean;
                d * d
            })
            .sum::<f64>()
            / n;
        let std_dev = variance.sqrt();
        if std_dev < 1e-9 {
            continue;
        }

        let mut ewma = entry.points[0].value;
        for pt in &entry.points {
            let expected = ewma;
            let z = (pt.value - mean) / std_dev;
            let ewma_z = (pt.value - expected) / std_dev;
            let effective_z = if z.abs() > ewma_z.abs() { z } else { ewma_z };

            if effective_z.abs() >= threshold {
                let kind = if effective_z > 0.0 { "spike" } else { "drop" };
                let severity = if effective_z.abs() >= threshold * 1.4 {
                    "critical"
                } else {
                    "warning"
                };
                events.push(AnomalyEvent {
                    series_key: entry.series_key.clone(),
                    metric: entry.metric.clone(),
                    tags: entry.tags.clone(),
                    timestamp_ms: pt.timestamp_ms,
                    value: pt.value,
                    expected_ewma: (expected * 100.0).round() / 100.0,
                    z_score: (effective_z * 100.0).round() / 100.0,
                    kind,
                    severity,
                });
            } else {
                // Only update baseline EWMA strongly on non-anomalous samples so spikes don't poison baseline
                ewma = alpha * pt.value + (1.0 - alpha) * ewma;
            }
        }
    }

    // Sort anomalies by highest absolute Z-score descending
    events.sort_by(|a, b| {
        b.z_score
            .abs()
            .partial_cmp(&a.z_score.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    events
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::parse_tags;

    #[test]
    fn test_zscore_and_ewma_spike_and_drop_detection() {
        let engine = StorageEngine::new_in_memory();
        let tags = parse_tags("host=node-1,env=prod");
        for i in 0..30 {
            let val = if i == 15 {
                150.0 // huge spike
            } else if i == 22 {
                -40.0 // sharp drop
            } else {
                50.0 + ((i % 3) as f64)
            };
            engine
                .write_point("cpu.usage", tags.clone(), 1_000_000 + i * 10_000, val)
                .unwrap();
        }

        let anomalies = detect_anomalies(&engine, Some("cpu.usage"), AnomalyConfig::default());
        assert!(
            anomalies.len() >= 2,
            "Expected spike and drop to be detected"
        );
        assert!(anomalies
            .iter()
            .any(|a| a.kind == "spike" && a.value == 150.0));
        assert!(anomalies
            .iter()
            .any(|a| a.kind == "drop" && a.value == -40.0));
    }
}
