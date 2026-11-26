# ChronosDB — Architectural & Engineering Project Plan

## 1. Executive Vision
**ChronosDB** is a self-hosted, zero-external-dependency, high-performance Time-Series & Metrics Database Engine written in Rust (`edition = "2021"`). Inspired by Facebook's **Gorilla** paper (*Pelkonen et al., VLDB 2015*) and Prometheus TSDB, ChronosDB combines bit-level **Delta-of-Delta timestamp encoding** and **XOR IEEE-754 floating-point compression** with a CRC32-protected Write-Ahead Log (`WAL`), an inverted tag index, downsampling rollup windows, statistical **Z-Score + EWMA anomaly detection**, and an embedded **ChronosDB Time-Series Studio UI**.

## 2. Core Engineering Pillars

| Module | File | Responsibility |
| :--- | :--- | :--- |
| **Compression Engine** | `src/compression.rs` | Bit-stream `BitWriter`/`BitReader`, Gorilla Delta-of-Delta timestamp compression (`1`, `9`, `12`, `16`, `68` bit variable buckets), and XOR floating-point meaningful bit window packing with exact lossless roundtrip. |
| **Storage & WAL** | `src/storage.rs` | Persistent `chronos.wal` with IEEE 802.3 CRC32 frame verification, corrupt frame rejection, inverted tag index `(key, value) -> BTreeSet<SeriesKey>`, retention compaction, and atomic snapshots. |
| **Query & Rollups** | `src/query.rs` | Tag matchers (`=`, `!=`, `=~`), time-range slicing, and bucketed downsampling (`raw`, `avg`, `min`, `max`, `sum`, `count`, `rate`, `p50`, `p95`, `p99`) over configurable windows (`10s`, `30s`, `1m`, `5m`, `1h`, `1d`). |
| **Anomaly Detector** | `src/anomaly.rs` | Statistical Z-Score (`(x - μ) / σ`) combined with outlier-resistant Exponentially Weighted Moving Average (`EWMA`) spike/drop detector and severity classifier (`warning` / `critical`). |
| **Security & Audit** | `src/security.rs` | Constant-time Bearer/`X-API-Key` authentication, per-IP sliding-window rate limiter, identifier sanitization, and bounded audit log ring buffer. |
| **HTTP API & Studio UI** | `src/http.rs`, `src/web.rs` | Multi-threaded HTTP/1.1 REST & line-protocol server, Prometheus `/metrics` exporter, and Cyan/Teal/Slate interactive SVG Time-Series Studio UI. |

## 3. Milestones & Verification Checklist
- [x] **Milestone 1**: Bit-exact Gorilla Delta-of-Delta & XOR float64 compression engine (`src/compression.rs`).
- [x] **Milestone 2**: CRC32-verified Write-Ahead Log, inverted label index, retention policy & atomic snapshots (`src/storage.rs`).
- [x] **Milestone 3**: Multi-series query planner, regex/glob label matchers, and percentile/rate rollup engine (`src/query.rs`).
- [x] **Milestone 4**: Z-Score & EWMA anomaly detection radar (`src/anomaly.rs`).
- [x] **Milestone 5**: Multi-threaded HTTP REST API, Prometheus exporter, and embedded Studio UI (`src/http.rs`, `src/web.rs`, `src/main.rs`).
- [x] **Milestone 6**: 19 unit & integration tests passing with zero clippy warnings and strict formatting.
