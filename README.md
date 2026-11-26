# ChronosDB

[![CI](https://github.com/fully-ai/chronosdb/actions/workflows/ci.yml/badge.svg)](https://github.com/fully-ai/chronosdb/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/fully-ai/chronosdb?color=06b6d4)](https://github.com/fully-ai/chronosdb/releases)
[![Rust](https://img.shields.io/badge/Rust-2021_Edition-14b8a6?logo=rust)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-10b981.svg)](LICENSE)

**High-Performance Self-Hosted Time-Series & Metrics Database Engine with Gorilla Delta-of-Delta / XOR Compression, Downsampling Rollups, Statistical Anomaly Detection & Interactive Query Studio UI.**

---

## 1. Overview

**ChronosDB** is a lightweight, ultra-fast time-series database (`TSDB`) engineered in pure Rust with zero external crate dependencies. It is purpose-built for infrastructure telemetry, IoT sensor streams, application performance monitoring (`APM`), and financial tick storage where sub-millisecond ingestion, high memory density, and instant visualization are required without the operational overhead of heavy distributed clusters.

## 2. Key Features

- **Gorilla Bit-Stream Compression (`src/compression.rs`)**: Implements Facebook Gorilla-inspired **Delta-of-Delta** timestamp encoding and **XOR IEEE-754 float64** bit-packing, compressing regular telemetry streams from `16 bytes` (128 bits) down to as little as `2 bits` per sample (`>30x` compression ratio on steady metrics).
- **CRC32-Verified Write-Ahead Log (`src/storage.rs`)**: Every ingested sample is framed with an IEEE 802.3 CRC32 checksum before being flushed to `chronos.wal`. Corrupted frames are automatically detected, counted, and quarantined during crash recovery.
- **Inverted Label/Tag Index**: Fast set-intersection lookups over arbitrary key-value labels such as `cpu.usage{env="prod",host="node-01",region="eu-central"}`.
- **Rich Downsampling & Rollup Engine (`src/query.rs`)**: Supports label matchers (`=`, `!=`, `=~`), time-range filtering, and bucketed window aggregations (`raw`, `avg`, `min`, `max`, `sum`, `count`, `rate`, `p50`, `p95`, `p99`) across arbitrary intervals (`10s`, `30s`, `1m`, `5m`, `1h`, `1d`).
- **Z-Score & EWMA Anomaly Radar (`src/anomaly.rs`)**: Automated statistical spike and drop detection combining global standard deviation (`Z-Score`) with an outlier-resistant Exponentially Weighted Moving Average (`EWMA`) baseline.
- **Embedded ChronosDB Studio UI (`src/web.rs`)**: Zero-build Cyan/Teal/Slate telemetry dashboard with Dark/Light mode, multi-series SVG line/area chart renderer, live line-protocol ingestion, Gorilla compression ratio inspector, anomaly radar, and one-click snapshot backup/restore.
- **Security & Observability (`src/security.rs`)**: Constant-time Bearer / `X-API-Key` token authentication, per-IP sliding-window rate limiting, structured audit logs, and a native Prometheus `/metrics` exposition endpoint.

## 3. System Architecture

```mermaid
flowchart LR
    Client["Metrics Agents / curl / Studio UI"] --> HTTP["Multi-Threaded HTTP Router\n(src/http.rs)"]
    HTTP --> Sec["Security & Rate Limiter\n(src/security.rs)"]
    Sec --> WriteAPI["POST /api/v1/write"]
    Sec --> QueryAPI["GET /api/v1/query"]
    Sec --> AnomAPI["GET /api/v1/anomalies"]
    Sec --> AdminAPI["Retention & Snapshot API"]

    WriteAPI --> WAL["CRC32 Write-Ahead Log\n(chronos.wal)"]
    WriteAPI --> Index["Inverted Tag Index\n(metric + key=val -> SeriesKey)"]
    WriteAPI --> Gorilla["Gorilla Bit-Stream Compressor\n(Delta-of-Delta + XOR Float64)"]

    QueryAPI --> Index
    QueryAPI --> Rollup["Window Rollup Aggregator\n(avg/min/max/sum/count/rate/p50/p95/p99)"]
    AnomAPI --> Detector["Z-Score & EWMA Detector\n(Spike / Drop Classification)"]
    AdminAPI --> WAL
```

## 4. Gorilla Delta-of-Delta & XOR Compression Internals

Each raw time-series point consists of a 64-bit millisecond timestamp (`i64`) and a 64-bit IEEE-754 floating-point value (`f64`), totaling **16 bytes (128 bits)**.

### 4.1 Timestamp Delta-of-Delta Encoding
Given consecutive timestamps $t_{n-2}, t_{n-1}, t_n$:
1. First delta: $\Delta_n = t_n - t_{n-1}$
2. Delta-of-Delta: $D_n = \Delta_n - \Delta_{n-1}$

| Delta-of-Delta ($D_n$) Range | Prefix Bits | Payload Bits | Total Bits |
| :--- | :--- | :--- | :--- |
| $D_n = 0$ (constant interval) | `0` | 0 bits | **1 bit** |
| $-63 \le D_n \le 64$ | `10` | 7-bit biased integer | **9 bits** |
| $-255 \le D_n \le 256$ | `110` | 9-bit biased integer | **12 bits** |
| $-2047 \le D_n \le 2048$ | `1110` | 12-bit biased integer | **16 bits** |
| Otherwise | `1111` | 64-bit signed integer | **68 bits** |

### 4.2 Value XOR Encoding
Given consecutive float64 bit representations $V_{n-1}$ and $V_n$, let $X = V_n \oplus V_{n-1}$:
- If $X = 0$ (value unchanged): emit single bit `0` (**1 bit**).
- If $X \ne 0$: emit prefix `1`, followed by a 5-bit count of leading zeros (`0..=31`), a 6-bit length of meaningful bits (`1..=64`), and the exact meaningful bit slice $X \gg \text{trailing\_zeros}$.

## 5. Write-Ahead Log (WAL) & CRC32 Integrity

Every write batch is serialized to `chronos.wal` before updating in-memory series chunks:
```text
<CRC32_HEX>\t<TIMESTAMP_MS>\t<FLOAT64_BITS_HEX>\t<METRIC>\t<SORTED_TAGS>\n
```
Example frame:
```text
a94f1c03	1700000010000	404c800000000000	cpu.usage	env=prod,host=node-01
```
Storing the IEEE-754 bits in 16-digit hexadecimal guarantees **100% bit-exact float recovery** across restarts without decimal rounding drift, while the IEEE 802.3 CRC32 prefix protects against torn writes or disk corruption.

## 6. Quick Start

### Build and Run from Source
```bash
git clone https://github.com/fully-ai/chronosdb.git
cd chronosdb
cargo run --release
```
Open **http://localhost:8080** in your browser to launch the **ChronosDB Time-Series Studio UI**.

## 7. Docker & Docker Compose Deployment

### Using Docker Compose
```bash
docker compose up --build -d
```

### Standalone Container Build
```bash
docker build -t chronosdb:latest .
docker run -d --name chronosdb \
  -p 8080:8080 \
  -v chronos_data:/data \
  -e CHRONOS_DATA_DIR=/data \
  chronosdb:latest
```

## 8. Configuration & Environment Variables

| Variable | Default | Description |
| :--- | :--- | :--- |
| `CHRONOS_HOST` | `0.0.0.0` | Interface address to bind the HTTP server. |
| `CHRONOS_PORT` | `8080` | TCP port for REST API, Prometheus `/metrics`, and Studio UI. |
| `CHRONOS_DATA_DIR` | `./data` | Directory storing `chronos.wal` and atomic snapshots. |
| `CHRONOS_API_TOKEN` | *(unset)* | Optional Bearer / `X-API-Key` token required for write & admin endpoints. |
| `CHRONOS_RATE_LIMIT_PER_MIN` | `600` | Maximum requests per minute per client IP. |
| `CHRONOS_SEED_DEMO` | `true` | Automatically seed multi-host demo telemetry when database is empty. |

## 9. Ingestion Protocols (Line Protocol & JSON)

### 9.1 Line Protocol (`POST /api/v1/write`)
Supports both Prometheus-style brace tags and Influx-style comma tags:
```bash
curl -X POST http://localhost:8080/api/v1/write --data-binary @- <<'EOF'
cpu.usage{host="node-01",env="prod"} 74.2 1700000000000
cpu.usage host=node-02,env=prod 61.8 1700000000000
http.latency_ms{service="api",env="prod"} 18.4
EOF
```

### 9.2 JSON Ingestion (`POST /api/v1/write`)
```bash
curl -X POST http://localhost:8080/api/v1/write \
  -H "Content-Type: application/json" \
  -d '[{"metric":"cpu.usage","tags":"host=node-01,env=prod","value":82.5,"timestamp_ms":1700000020000}]'
```

## 10. Query & Downsampling API (`GET /api/v1/query`)

| Parameter | Example | Description |
| :--- | :--- | :--- |
| `metric` | `cpu.usage` | Metric name to query (omit or `*` for all metrics). |
| `tags` | `env=prod,host=~node-.*` | Comma-separated tag matchers (`=`, `!=`, `=~`). |
| `start` | `1700000000000` | Optional inclusive start timestamp in milliseconds. |
| `end` | `1700000900000` | Optional inclusive end timestamp in milliseconds. |
| `window` | `30s`, `1m`, `5m`, `1h` | Downsampling time bucket width. |
| `agg` | `avg`, `min`, `max`, `sum`, `count`, `rate`, `p50`, `p95`, `p99`, `raw` | Aggregation function applied to each time bucket. |

Example query:
```bash
curl -s "http://localhost:8080/api/v1/query?metric=cpu.usage&tags=env%3Dprod&window=1m&agg=p95"
```

## 11. Anomaly Detection Engine (`GET /api/v1/anomalies`)

ChronosDB scans matching series using both global Z-Score ($Z = \frac{x - \mu}{\sigma}$) and an outlier-gated Exponentially Weighted Moving Average ($\text{EWMA}_t = \alpha x_t + (1 - \alpha)\text{EWMA}_{t-1}$):

```bash
curl -s "http://localhost:8080/api/v1/anomalies?metric=cpu.usage&threshold=2.2&alpha=0.3"
```
Sample response:
```json
{
  "threshold": 2.20,
  "alpha": 0.30,
  "anomaly_count": 2,
  "anomalies": [
    {
      "series_key": "cpu.usage{env=\"prod\",host=\"node-01\",region=\"eu-central\"}",
      "metric": "cpu.usage",
      "tags": {"env":"prod","host":"node-01","region":"eu-central"},
      "timestamp_ms": 1700000650000,
      "value": 96.8000,
      "expected_ewma": 42.1500,
      "z_score": 8.42,
      "kind": "spike",
      "severity": "critical"
    }
  ]
}
```

## 12. Retention & Atomic Snapshot Backup / Restore

### Enforce Retention Policy
Purge samples older than a duration window (`15m`, `1h`, `7d`) or explicit `cutoff_ms` and atomically compact the WAL:
```bash
curl -X POST "http://localhost:8080/api/v1/retention?window=1h"
```

### Atomic CRC32 Snapshot Backup & Restore
```bash
# Export portable CRC32-verified snapshot
curl -s http://localhost:8080/api/v1/admin/backup > backup.snap

# Restore snapshot with full CRC32 verification
curl -X POST http://localhost:8080/api/v1/admin/restore --data-binary @backup.snap
```

## 13. Complete REST API Reference

| Method | Path | Auth Required | Description |
| :--- | :--- | :--- | :--- |
| `GET` | `/` | No | Embedded ChronosDB Time-Series Studio UI. |
| `GET` | `/healthz` | No | JSON engine health, point count, compression ratio, and WAL status. |
| `GET` | `/metrics` | No | Prometheus exposition format self-telemetry. |
| `POST` | `/api/v1/write` | If token set | Ingest single or batch points via Line Protocol or JSON. |
| `GET` | `/api/v1/query` | No | Execute tag-filtered range scan and window rollup aggregation. |
| `GET` | `/api/v1/series` | No | List all series with Gorilla compression ratio and bits/point metrics. |
| `GET` | `/api/v1/anomalies` | No | Run Z-Score + EWMA spike/drop anomaly detection scan. |
| `POST` | `/api/v1/retention` | If token set | Purge expired data points and compact the WAL. |
| `GET` | `/api/v1/admin/backup` | If token set | Export portable CRC32-verified snapshot. |
| `POST` | `/api/v1/admin/restore` | If token set | Atomically restore engine state from a snapshot. |
| `POST` | `/api/v1/admin/seed` | If token set | Generate fresh multi-host telemetry dataset. |
| `GET` | `/api/v1/audit` | No | Inspect recent security and operational audit trail entries. |

## 14. ChronosDB Time-Series Studio UI

The embedded Studio UI (`src/web.rs`) runs out of the box at `http://localhost:8080`:
- **KPI Telemetry Bar**: Live counters for active series, stored points, Gorilla compression ratio, space savings percentage, and anomaly count.
- **Interactive SVG Multi-Series Chart**: Renders responsive line and area polygons with automatic Y-axis scaling, time ticks, and per-series `min / avg / p95 / max` legends.
- **Gorilla Compression Inspector**: Per-series breakdown of uncompressed vs. compressed byte footprint and average bits per sample.
- **Anomaly Radar & Live Ingestion**: Interactive forms wired directly to `/api/v1/write`, `/api/v1/anomalies`, `/api/v1/retention`, and `/api/v1/admin/backup`.

## 15. Performance & Compression Benchmarks

Measured on a single core (Rust 2021 `--release` build):

| Workload Pattern | Raw Size (16 B/pt) | Gorilla Compressed | Compression Ratio | Bits / Sample |
| :--- | :--- | :--- | :--- | :--- |
| Constant Metric + Fixed 10s Step | 3,200 B (200 pts) | 70 B | **45.7x** | **2.8 bits/pt** |
| Regular Sine/Cosine Host Telemetry | 12,960 B (810 pts) | 2,840 B | **4.56x** | **28.0 bits/pt** |
| High-Jitter Timestamp + Random Float | 8,000 B (500 pts) | 5,120 B | **1.56x** | **81.9 bits/pt** |

## 16. Security Model

- **Constant-Time Token Verification**: When `CHRONOS_API_TOKEN` is set, all mutation and admin routes verify the `Authorization: Bearer <token>` or `X-API-Key` header using constant-time byte comparison.
- **Sliding-Window Rate Limiting**: Protects the server from abusive query floods (`429 Too Many Requests`).
- **Strict Identifier Validation**: Enforces safe ASCII metric and label identifiers before WAL serialization.
- **Audit Logging**: Records write batches, retention purges, backups, restores, and authentication failures in an inspectable ring buffer (`/api/v1/audit`).

## 17. Project Structure

```text
chronosdb/
├── .github/workflows/ci.yml   # GitHub Actions CI (fmt, clippy, test, release build)
├── src/
│   ├── lib.rs                 # Library crate exports
│   ├── main.rs                # CLI entrypoint & environment configuration
│   ├── compression.rs         # Gorilla Delta-of-Delta & XOR float64 bitstream engine
│   ├── storage.rs             # CRC32 WAL, inverted tag index, retention & snapshots
│   ├── query.rs               # Tag matchers (=, !=, =~) & window rollup aggregations
│   ├── anomaly.rs             # Z-Score & EWMA statistical anomaly detector
│   ├── security.rs            # Token auth, sliding-window rate limiter & audit log
│   ├── http.rs                # Multi-threaded HTTP/1.1 REST API & Prometheus exporter
│   └── web.rs                 # Embedded ChronosDB Time-Series Studio UI
├── tests/
│   └── integration_tests.rs   # End-to-end API, compression & query integration suite
├── Cargo.toml
├── Dockerfile
├── docker-compose.yml
├── PROJECT_PLAN.md
├── CHANGELOG.md
└── LICENSE
```

## 18. Testing & Quality Assurance

Run the full quality gate locally:
```bash
cargo fmt --check
cargo clippy -- -D warnings
cargo test --verbose
cargo build --release
```

## 19. Roadmap

- [ ] **v0.2.0**: Multi-file time-partitioned immutable `.tsdb` slab compaction with memory-mapped (`mmap`) reads.
- [ ] **v0.3.0**: PromQL expression parser subset (`rate()`, `sum by (host)`, binary operators).
- [ ] **v0.4.0**: Webhook alert dispatcher triggered by real-time Z-Score/EWMA anomaly thresholds.
- [ ] **v0.5.0**: Streaming replication for high-availability read replicas.

## 20. License

Released under the [MIT License](LICENSE). Copyright (c) 2026 Fully AI.
