# Changelog

All notable changes to **ChronosDB** will be documented in this file.

## [v0.1.0] - 2026-11-26

### Added
- **Gorilla Compression Engine (`src/compression.rs`)**: Bit-level Delta-of-Delta timestamp encoding and XOR floating-point value compression with 100% lossless roundtrip and per-series compression ratio telemetry.
- **Persistent Storage & CRC32 WAL (`src/storage.rs`)**: Write-Ahead Log (`chronos.wal`) with IEEE 802.3 CRC32 frame verification, automatic corrupt frame quarantine, inverted tag index, retention policy compaction, and portable atomic snapshot backup & restore.
- **Query & Downsampling Rollup Engine (`src/query.rs`)**: Tag matchers (`=`, `!=`, `=~`), time-range filtering, and window rollup aggregations (`raw`, `avg`, `min`, `max`, `sum`, `count`, `rate`, `p50`, `p95`, `p99`) over configurable windows (`10s`, `30s`, `1m`, `5m`, `1h`, `1d`).
- **Statistical Anomaly Detector (`src/anomaly.rs`)**: Combined Z-Score and outlier-resistant Exponentially Weighted Moving Average (`EWMA`) spike/drop detector with `warning` and `critical` severity classification.
- **Security & Audit (`src/security.rs`)**: Constant-time Bearer/`X-API-Key` token authentication, sliding-window IP rate limiter, identifier validation, and structured audit trail (`/api/v1/audit`).
- **HTTP REST Server & ChronosDB Studio UI (`src/http.rs`, `src/web.rs`)**: Multi-threaded HTTP server, Prometheus `/metrics` exposition endpoint, Line Protocol & JSON write support, and interactive Cyan/Teal/Slate SVG Studio UI.
