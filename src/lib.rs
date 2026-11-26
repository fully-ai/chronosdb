//! # ChronosDB
//!
//! High-performance time-series and metrics database engine featuring:
//! - **Gorilla Compression**: Delta-of-Delta timestamp encoding and XOR floating-point bit packing.
//! - **Persistent Storage**: CRC32-verified Write-Ahead Log (WAL), inverted tag index, retention policies, and atomic snapshots.
//! - **Query & Rollup Engine**: Label matchers (`=`, `!=`, `=~`) and window aggregations (`avg`, `min`, `max`, `sum`, `count`, `rate`, `p50`, `p95`, `p99`).
//! - **Anomaly Detection**: Statistical Z-Score and Exponentially Weighted Moving Average (EWMA) spike/drop detector.
//! - **Security & Audit**: Scoped API token authentication, sliding-window rate limiting, and audit trails.
//! - **HTTP Server & Studio UI**: Multi-threaded REST API, Prometheus `/metrics` endpoint, and embedded ChronosDB Studio UI.

pub mod anomaly;
pub mod compression;
pub mod http;
pub mod query;
pub mod security;
pub mod storage;
pub mod web;
