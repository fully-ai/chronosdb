//! Persistent time-series storage engine with CRC32-verified WAL, inverted tag index,
//! retention enforcement, and atomic snapshots.

use crate::compression::{CompressedChunk, DataPoint};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Compute standard IEEE 802.3 CRC32 checksum over a byte slice.
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// Build a canonical series identifier such as `cpu.usage{env="prod",host="node-1"}`.
pub fn format_series_key(metric: &str, tags: &BTreeMap<String, String>) -> String {
    if tags.is_empty() {
        return metric.to_string();
    }
    let pairs: Vec<String> = tags
        .iter()
        .map(|(k, v)| format!("{}=\"{}\"", k, v))
        .collect();
    format!("{}{{{}}}", metric, pairs.join(","))
}

/// Parse a `k1=v1,k2=v2` tag string into a sorted `BTreeMap`.
pub fn parse_tags(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let trimmed = raw
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .trim();
    if trimmed.is_empty() {
        return map;
    }
    for part in trimmed.split(',') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            let v = v.trim().trim_matches('"').trim_matches('\'');
            if !k.is_empty() {
                map.insert(k.to_string(), v.to_string());
            }
        }
    }
    map
}

/// Summary metadata and compression statistics for a single series.
#[derive(Debug, Clone)]
pub struct SeriesSummary {
    pub series_key: String,
    pub metric: String,
    pub tags: BTreeMap<String, String>,
    pub point_count: usize,
    pub min_ts: i64,
    pub max_ts: i64,
    pub last_value: f64,
    pub raw_bytes: usize,
    pub compressed_bytes: usize,
    pub compression_ratio: f64,
    pub space_savings_pct: f64,
    pub bits_per_point: f64,
}

/// Engine-wide telemetry and storage statistics.
#[derive(Debug, Clone)]
pub struct StorageStats {
    pub total_series: usize,
    pub total_points: usize,
    pub total_raw_bytes: usize,
    pub total_compressed_bytes: usize,
    pub overall_compression_ratio: f64,
    pub overall_space_savings_pct: f64,
    pub wal_records_replayed: usize,
    pub wal_corrupt_frames: usize,
    pub writes_total: u64,
    pub queries_total: u64,
    pub last_retention_purged: usize,
}

/// Single write request item.
#[derive(Debug, Clone)]
pub struct WriteSample {
    pub metric: String,
    pub tags: BTreeMap<String, String>,
    pub timestamp_ms: i64,
    pub value: f64,
}

#[derive(Debug, Clone)]
pub(crate) struct TimeSeriesEntry {
    pub series_key: String,
    pub metric: String,
    pub tags: BTreeMap<String, String>,
    pub points: Vec<DataPoint>,
    pub chunk: CompressedChunk,
}

impl TimeSeriesEntry {
    fn new(series_key: String, metric: String, tags: BTreeMap<String, String>) -> Self {
        Self {
            series_key,
            metric,
            tags,
            points: Vec::new(),
            chunk: CompressedChunk::compress(&[]),
        }
    }

    fn insert_point(&mut self, pt: DataPoint) {
        match self
            .points
            .binary_search_by_key(&pt.timestamp_ms, |p| p.timestamp_ms)
        {
            Ok(idx) => self.points[idx] = pt,
            Err(idx) => self.points.insert(idx, pt),
        }
        self.chunk = CompressedChunk::compress(&self.points);
    }

    fn recompute_chunk(&mut self) {
        self.chunk = CompressedChunk::compress(&self.points);
    }
}

struct StorageInner {
    data_dir: Option<PathBuf>,
    wal_file: Option<File>,
    series: BTreeMap<String, TimeSeriesEntry>,
    metric_index: BTreeMap<String, BTreeSet<String>>,
    tag_index: BTreeMap<(String, String), BTreeSet<String>>,
    wal_records_replayed: usize,
    wal_corrupt_frames: usize,
    writes_total: u64,
    queries_total: u64,
    last_retention_purged: usize,
}

/// Thread-safe persistent time-series storage engine.
#[derive(Clone)]
pub struct StorageEngine {
    inner: Arc<RwLock<StorageInner>>,
}

impl StorageEngine {
    /// Create an in-memory storage engine (useful for fast unit testing).
    pub fn new_in_memory() -> Self {
        Self {
            inner: Arc::new(RwLock::new(StorageInner {
                data_dir: None,
                wal_file: None,
                series: BTreeMap::new(),
                metric_index: BTreeMap::new(),
                tag_index: BTreeMap::new(),
                wal_records_replayed: 0,
                wal_corrupt_frames: 0,
                writes_total: 0,
                queries_total: 0,
                last_retention_purged: 0,
            })),
        }
    }

    /// Open or create a persistent storage engine backed by a directory and CRC32 WAL.
    pub fn open<P: AsRef<Path>>(dir: P) -> Result<Self, String> {
        let data_dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&data_dir)
            .map_err(|e| format!("failed to create data directory {:?}: {}", data_dir, e))?;

        let wal_path = data_dir.join("chronos.wal");
        let mut inner = StorageInner {
            data_dir: Some(data_dir),
            wal_file: None,
            series: BTreeMap::new(),
            metric_index: BTreeMap::new(),
            tag_index: BTreeMap::new(),
            wal_records_replayed: 0,
            wal_corrupt_frames: 0,
            writes_total: 0,
            queries_total: 0,
            last_retention_purged: 0,
        };

        if wal_path.exists() {
            let file = File::open(&wal_path)
                .map_err(|e| format!("failed to open WAL {:?}: {}", wal_path, e))?;
            let reader = BufReader::new(file);
            for line in reader.lines() {
                let line = match line {
                    Ok(l) => l,
                    Err(_) => {
                        inner.wal_corrupt_frames += 1;
                        continue;
                    }
                };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                match Self::parse_wal_frame(trimmed) {
                    Ok(sample) => {
                        Self::apply_sample_no_chunk(&mut inner, sample);
                        inner.wal_records_replayed += 1;
                    }
                    Err(_) => {
                        inner.wal_corrupt_frames += 1;
                    }
                }
            }
            for entry in inner.series.values_mut() {
                entry.recompute_chunk();
            }
        }

        let wal_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)
            .map_err(|e| format!("failed to open WAL for appending: {}", e))?;
        inner.wal_file = Some(wal_file);

        Ok(Self {
            inner: Arc::new(RwLock::new(inner)),
        })
    }

    fn encode_wal_frame(sample: &WriteSample) -> String {
        let mut tag_parts = Vec::with_capacity(sample.tags.len());
        for (k, v) in &sample.tags {
            tag_parts.push(format!("{}={}", k, v));
        }
        let tags_str = tag_parts.join(",");
        let payload = format!(
            "{}\t{:016x}\t{}\t{}",
            sample.timestamp_ms,
            sample.value.to_bits(),
            sample.metric,
            tags_str
        );
        let checksum = crc32(payload.as_bytes());
        format!("{:08x}\t{}\n", checksum, payload)
    }

    fn parse_wal_frame(line: &str) -> Result<WriteSample, String> {
        let (crc_hex, payload) = line
            .split_once('\t')
            .ok_or_else(|| "missing CRC delimiter".to_string())?;
        let expected_crc =
            u32::from_str_radix(crc_hex, 16).map_err(|_| "invalid CRC hex".to_string())?;
        let actual_crc = crc32(payload.as_bytes());
        if expected_crc != actual_crc {
            return Err(format!(
                "CRC32 mismatch: expected {:08x}, got {:08x}",
                expected_crc, actual_crc
            ));
        }

        let mut parts = payload.splitn(4, '\t');
        let ts_str = parts.next().ok_or("missing timestamp")?;
        let val_hex = parts.next().ok_or("missing value")?;
        let metric = parts.next().ok_or("missing metric")?;
        let tags_raw = parts.next().unwrap_or("");

        let timestamp_ms = ts_str
            .parse::<i64>()
            .map_err(|_| "invalid timestamp".to_string())?;
        let val_bits =
            u64::from_str_radix(val_hex, 16).map_err(|_| "invalid value hex".to_string())?;
        let value = f64::from_bits(val_bits);
        let tags = parse_tags(tags_raw);

        Ok(WriteSample {
            metric: metric.to_string(),
            tags,
            timestamp_ms,
            value,
        })
    }

    fn index_series(
        inner: &mut StorageInner,
        series_key: &str,
        metric: &str,
        tags: &BTreeMap<String, String>,
    ) {
        inner
            .metric_index
            .entry(metric.to_string())
            .or_default()
            .insert(series_key.to_string());
        for (k, v) in tags {
            inner
                .tag_index
                .entry((k.clone(), v.clone()))
                .or_default()
                .insert(series_key.to_string());
        }
    }

    fn apply_sample_no_chunk(inner: &mut StorageInner, sample: WriteSample) {
        let series_key = format_series_key(&sample.metric, &sample.tags);
        if !inner.series.contains_key(&series_key) {
            Self::index_series(inner, &series_key, &sample.metric, &sample.tags);
            inner.series.insert(
                series_key.clone(),
                TimeSeriesEntry::new(series_key.clone(), sample.metric, sample.tags),
            );
        }
        if let Some(entry) = inner.series.get_mut(&series_key) {
            let pt = DataPoint::new(sample.timestamp_ms, sample.value);
            match entry
                .points
                .binary_search_by_key(&pt.timestamp_ms, |p| p.timestamp_ms)
            {
                Ok(idx) => entry.points[idx] = pt,
                Err(idx) => entry.points.insert(idx, pt),
            }
        }
    }

    /// Write a single time-series data point.
    pub fn write_point(
        &self,
        metric: &str,
        tags: BTreeMap<String, String>,
        timestamp_ms: i64,
        value: f64,
    ) -> Result<String, String> {
        let sample = WriteSample {
            metric: metric.to_string(),
            tags,
            timestamp_ms,
            value,
        };
        let key = format_series_key(&sample.metric, &sample.tags);
        self.write_batch(vec![sample])?;
        Ok(key)
    }

    /// Write a batch of samples atomically into the WAL and in-memory Gorilla chunks.
    pub fn write_batch(&self, samples: Vec<WriteSample>) -> Result<usize, String> {
        if samples.is_empty() {
            return Ok(0);
        }
        let mut inner = self
            .inner
            .write()
            .map_err(|_| "storage lock poisoned".to_string())?;

        if let Some(ref mut wal) = inner.wal_file {
            let mut buf = String::new();
            for s in &samples {
                buf.push_str(&Self::encode_wal_frame(s));
            }
            wal.write_all(buf.as_bytes())
                .and_then(|_| wal.flush())
                .map_err(|e| format!("WAL write error: {}", e))?;
        }

        let mut touched_keys = BTreeSet::new();
        let count = samples.len();
        for sample in samples {
            let key = format_series_key(&sample.metric, &sample.tags);
            touched_keys.insert(key.clone());
            if !inner.series.contains_key(&key) {
                Self::index_series(&mut inner, &key, &sample.metric, &sample.tags);
                inner.series.insert(
                    key.clone(),
                    TimeSeriesEntry::new(key.clone(), sample.metric, sample.tags),
                );
            }
            if let Some(entry) = inner.series.get_mut(&key) {
                let pt = DataPoint::new(sample.timestamp_ms, sample.value);
                if samples_len_small(count) {
                    entry.insert_point(pt);
                    touched_keys.remove(&key);
                } else {
                    match entry
                        .points
                        .binary_search_by_key(&pt.timestamp_ms, |p| p.timestamp_ms)
                    {
                        Ok(idx) => entry.points[idx] = pt,
                        Err(idx) => entry.points.insert(idx, pt),
                    }
                }
            }
        }

        for key in touched_keys {
            if let Some(entry) = inner.series.get_mut(&key) {
                entry.recompute_chunk();
            }
        }

        inner.writes_total += count as u64;
        Ok(count)
    }

    /// Increment query counter.
    pub fn record_query(&self) {
        if let Ok(mut inner) = self.inner.write() {
            inner.queries_total += 1;
        }
    }

    /// List all series (optionally filtered by metric substring) with compression telemetry.
    pub fn list_series(&self, metric_filter: Option<&str>) -> Vec<SeriesSummary> {
        let inner = match self.inner.read() {
            Ok(g) => g,
            Err(_) => return Vec::new(),
        };

        let mut out = Vec::new();
        for entry in inner.series.values() {
            if let Some(f) = metric_filter {
                if !f.is_empty() && !entry.metric.contains(f) && !entry.series_key.contains(f) {
                    continue;
                }
            }
            let last_value = entry.points.last().map(|p| p.value).unwrap_or(0.0);
            out.push(SeriesSummary {
                series_key: entry.series_key.clone(),
                metric: entry.metric.clone(),
                tags: entry.tags.clone(),
                point_count: entry.points.len(),
                min_ts: entry.chunk.min_ts,
                max_ts: entry.chunk.max_ts,
                last_value,
                raw_bytes: entry.chunk.raw_bytes,
                compressed_bytes: entry.chunk.compressed_bytes.len(),
                compression_ratio: entry.chunk.compression_ratio(),
                space_savings_pct: entry.chunk.space_savings_pct(),
                bits_per_point: entry.chunk.bits_per_point(),
            });
        }
        out
    }

    /// Retrieve candidate series matching an optional metric name and exact `(key, value)` pairs via the inverted index.
    pub(crate) fn matching_entries(
        &self,
        metric: Option<&str>,
        exact_tags: &[(String, String)],
    ) -> Vec<TimeSeriesEntry> {
        let inner = match self.inner.read() {
            Ok(g) => g,
            Err(_) => return Vec::new(),
        };

        let mut candidate_keys: Option<BTreeSet<String>> = None;

        if let Some(m) = metric {
            if !m.is_empty() && m != "*" {
                let keys = inner.metric_index.get(m).cloned().unwrap_or_default();
                candidate_keys = Some(keys);
            }
        }

        for (k, v) in exact_tags {
            let tag_keys = inner
                .tag_index
                .get(&(k.clone(), v.clone()))
                .cloned()
                .unwrap_or_default();
            candidate_keys = Some(match candidate_keys {
                Some(existing) => existing.intersection(&tag_keys).cloned().collect(),
                None => tag_keys,
            });
        }

        match candidate_keys {
            Some(keys) => keys
                .into_iter()
                .filter_map(|k| inner.series.get(&k).cloned())
                .collect(),
            None => inner.series.values().cloned().collect(),
        }
    }

    /// Enforce a retention cutoff timestamp (`timestamp_ms < cutoff_ms` are purged) and compact the WAL.
    pub fn enforce_retention(&self, cutoff_ms: i64) -> Result<usize, String> {
        let mut inner = self
            .inner
            .write()
            .map_err(|_| "storage lock poisoned".to_string())?;

        let mut purged = 0usize;
        for entry in inner.series.values_mut() {
            let before = entry.points.len();
            entry.points.retain(|p| p.timestamp_ms >= cutoff_ms);
            let after = entry.points.len();
            if before != after {
                purged += before - after;
                entry.recompute_chunk();
            }
        }

        inner.last_retention_purged = purged;
        Self::rewrite_wal_locked(&mut inner)?;
        Ok(purged)
    }

    fn rewrite_wal_locked(inner: &mut StorageInner) -> Result<(), String> {
        let data_dir = match inner.data_dir {
            Some(ref d) => d.clone(),
            None => return Ok(()),
        };
        let tmp_path = data_dir.join("chronos.wal.tmp");
        let wal_path = data_dir.join("chronos.wal");

        {
            let mut tmp_file =
                File::create(&tmp_path).map_err(|e| format!("failed to create temp WAL: {}", e))?;
            for entry in inner.series.values() {
                for pt in &entry.points {
                    let frame = Self::encode_wal_frame(&WriteSample {
                        metric: entry.metric.clone(),
                        tags: entry.tags.clone(),
                        timestamp_ms: pt.timestamp_ms,
                        value: pt.value,
                    });
                    tmp_file
                        .write_all(frame.as_bytes())
                        .map_err(|e| format!("failed writing temp WAL: {}", e))?;
                }
            }
            tmp_file
                .flush()
                .map_err(|e| format!("failed flushing temp WAL: {}", e))?;
        }

        fs::rename(&tmp_path, &wal_path).map_err(|e| format!("failed atomic WAL rename: {}", e))?;
        let reopened = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)
            .map_err(|e| format!("failed reopening WAL: {}", e))?;
        inner.wal_file = Some(reopened);
        Ok(())
    }

    /// Export a portable line-delimited CRC32 snapshot for atomic backup.
    pub fn export_snapshot(&self) -> Result<String, String> {
        let inner = self
            .inner
            .read()
            .map_err(|_| "storage lock poisoned".to_string())?;
        let mut out = String::from("# CHRONOSDB SNAPSHOT v1\n");
        for entry in inner.series.values() {
            for pt in &entry.points {
                let frame = Self::encode_wal_frame(&WriteSample {
                    metric: entry.metric.clone(),
                    tags: entry.tags.clone(),
                    timestamp_ms: pt.timestamp_ms,
                    value: pt.value,
                });
                out.push_str(&frame);
            }
        }
        Ok(out)
    }

    /// Restore samples from a portable snapshot string (verifying CRC32 on every frame).
    pub fn restore_snapshot(
        &self,
        snapshot: &str,
        replace_existing: bool,
    ) -> Result<usize, String> {
        let mut samples = Vec::new();
        for line in snapshot.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let sample = Self::parse_wal_frame(trimmed)?;
            samples.push(sample);
        }

        if replace_existing {
            let mut inner = self
                .inner
                .write()
                .map_err(|_| "storage lock poisoned".to_string())?;
            inner.series.clear();
            inner.metric_index.clear();
            inner.tag_index.clear();
            Self::rewrite_wal_locked(&mut inner)?;
        }

        self.write_batch(samples)
    }

    /// Aggregate overall engine statistics.
    pub fn stats(&self) -> StorageStats {
        let inner = match self.inner.read() {
            Ok(g) => g,
            Err(_) => {
                return StorageStats {
                    total_series: 0,
                    total_points: 0,
                    total_raw_bytes: 0,
                    total_compressed_bytes: 0,
                    overall_compression_ratio: 1.0,
                    overall_space_savings_pct: 0.0,
                    wal_records_replayed: 0,
                    wal_corrupt_frames: 0,
                    writes_total: 0,
                    queries_total: 0,
                    last_retention_purged: 0,
                }
            }
        };

        let total_series = inner.series.len();
        let mut total_points = 0usize;
        let mut total_raw_bytes = 0usize;
        let mut total_compressed_bytes = 0usize;

        for entry in inner.series.values() {
            total_points += entry.points.len();
            total_raw_bytes += entry.chunk.raw_bytes;
            total_compressed_bytes += entry.chunk.compressed_bytes.len();
        }

        let overall_compression_ratio = if total_compressed_bytes == 0 {
            1.0
        } else {
            (total_raw_bytes as f64) / (total_compressed_bytes as f64)
        };

        let overall_space_savings_pct =
            if total_raw_bytes == 0 || total_compressed_bytes >= total_raw_bytes {
                0.0
            } else {
                (1.0 - (total_compressed_bytes as f64 / total_raw_bytes as f64)) * 100.0
            };

        StorageStats {
            total_series,
            total_points,
            total_raw_bytes,
            total_compressed_bytes,
            overall_compression_ratio,
            overall_space_savings_pct,
            wal_records_replayed: inner.wal_records_replayed,
            wal_corrupt_frames: inner.wal_corrupt_frames,
            writes_total: inner.writes_total,
            queries_total: inner.queries_total,
            last_retention_purged: inner.last_retention_purged,
        }
    }

    /// Seed realistic multi-host telemetry data with intentional spikes/drops for immediate Studio visualization.
    pub fn seed_demo_telemetry(&self) -> Result<usize, String> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(1_700_000_000_000);
        let step_ms = 10_000_i64; // 10s resolution
        let count = 90_i64; // 15 minutes of 10-second telemetry
        let start_ms = now_ms - (count * step_ms);

        let hosts = [
            ("node-01", "prod", "eu-central", 42.0, 68.5, 14.0),
            ("node-02", "prod", "us-east", 51.0, 74.0, 18.5),
            ("node-03", "staging", "eu-central", 28.0, 49.0, 11.0),
        ];

        let mut samples = Vec::with_capacity((count as usize) * hosts.len() * 3);
        for (h_idx, &(host, env, region, base_cpu, base_mem, base_lat)) in hosts.iter().enumerate()
        {
            let mut tags = BTreeMap::new();
            tags.insert("host".to_string(), host.to_string());
            tags.insert("env".to_string(), env.to_string());
            tags.insert("region".to_string(), region.to_string());

            for i in 0..count {
                let ts = start_ms + i * step_ms;
                let phase = (i as f64) * 0.22 + (h_idx as f64);
                let wave = phase.sin() * 3.5;

                // Inject deterministic anomaly spike at i == 65 and drop at i == 78
                let cpu_val = if i == 65 && h_idx == 0 {
                    96.8
                } else if i == 78 && h_idx == 1 {
                    11.2
                } else {
                    ((base_cpu + wave) * 10.0).round() / 10.0
                };

                let mem_val = if i % 4 == 0 {
                    base_mem + ((i / 4) as f64 * 0.1)
                } else {
                    base_mem
                };

                let lat_val = if i == 66 && h_idx == 0 {
                    148.5
                } else {
                    ((base_lat + (phase.cos() * 1.8)) * 10.0).round() / 10.0
                };

                samples.push(WriteSample {
                    metric: "cpu.usage".to_string(),
                    tags: tags.clone(),
                    timestamp_ms: ts,
                    value: cpu_val,
                });
                samples.push(WriteSample {
                    metric: "memory.used_pct".to_string(),
                    tags: tags.clone(),
                    timestamp_ms: ts,
                    value: mem_val,
                });
                samples.push(WriteSample {
                    metric: "http.latency_ms".to_string(),
                    tags: tags.clone(),
                    timestamp_ms: ts,
                    value: lat_val,
                });
            }
        }

        self.write_batch(samples)
    }
}

fn samples_len_small(n: usize) -> bool {
    n <= 4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wal_persistence_and_corrupt_frame_rejection() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "chronosdb_test_wal_{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));

        {
            let engine = StorageEngine::open(&tmp_dir).expect("open storage");
            let tags = parse_tags("host=node-1,env=prod");
            engine
                .write_point("cpu.usage", tags.clone(), 1_700_000_000_000, 55.5)
                .unwrap();
            engine
                .write_point("cpu.usage", tags, 1_700_000_010_000, 57.0)
                .unwrap();
        }

        // Append a corrupt WAL line with invalid CRC32
        let wal_path = tmp_dir.join("chronos.wal");
        {
            let mut f = OpenOptions::new().append(true).open(&wal_path).unwrap();
            writeln!(
                f,
                "deadbeef\t1700000020000\t404c800000000000\tcpu.usage\thost=node-1"
            )
            .unwrap();
        }

        let reopened = StorageEngine::open(&tmp_dir).expect("reopen storage");
        let stats = reopened.stats();
        assert_eq!(stats.wal_records_replayed, 2);
        assert_eq!(stats.wal_corrupt_frames, 1);
        assert_eq!(stats.total_points, 2);

        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_retention_and_snapshot_roundtrip() {
        let engine = StorageEngine::new_in_memory();
        let tags = parse_tags("host=alpha");
        engine
            .write_point("disk.iops", tags.clone(), 1_000, 100.0)
            .unwrap();
        engine
            .write_point("disk.iops", tags.clone(), 2_000, 200.0)
            .unwrap();
        engine.write_point("disk.iops", tags, 3_000, 300.0).unwrap();

        let snapshot = engine.export_snapshot().unwrap();
        let purged = engine.enforce_retention(2_500).unwrap();
        assert_eq!(purged, 2);
        assert_eq!(engine.stats().total_points, 1);

        let restored = engine.restore_snapshot(&snapshot, true).unwrap();
        assert_eq!(restored, 3);
        assert_eq!(engine.stats().total_points, 3);
    }
}
