//! Security middleware: scoped API token authentication, sliding-window rate limiter,
//! input validation, and structured audit trail.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// A recorded security or operational audit event.
#[derive(Debug, Clone)]
pub struct AuditEntry {
    pub timestamp_ms: i64,
    pub action: String,
    pub detail: String,
    pub status: String,
}

struct SecurityInner {
    api_token: Option<String>,
    rate_limit_per_min: usize,
    client_windows: HashMap<String, VecDeque<i64>>,
    audit_log: VecDeque<AuditEntry>,
}

/// Thread-safe security controller for API authentication, rate limiting, and auditing.
#[derive(Clone)]
pub struct SecurityManager {
    inner: Arc<Mutex<SecurityInner>>,
}

impl SecurityManager {
    pub fn new(api_token: Option<String>, rate_limit_per_min: usize) -> Self {
        let clean_token = api_token
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty());
        Self {
            inner: Arc::new(Mutex::new(SecurityInner {
                api_token: clean_token,
                rate_limit_per_min: rate_limit_per_min.max(1),
                client_windows: HashMap::new(),
                audit_log: VecDeque::with_capacity(128),
            })),
        }
    }

    /// Check whether an API token is configured.
    pub fn requires_auth(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.api_token.is_some())
            .unwrap_or(false)
    }

    /// Verify an incoming token against the configured API token (if any).
    pub fn verify_token(&self, provided: Option<&str>) -> bool {
        let guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        match guard.api_token {
            None => true,
            Some(ref expected) => {
                if let Some(raw) = provided {
                    let cleaned = raw.trim().trim_start_matches("Bearer ").trim();
                    constant_time_eq(cleaned.as_bytes(), expected.as_bytes())
                } else {
                    false
                }
            }
        }
    }

    /// Enforce sliding-window rate limit (60-second window) for a client identifier.
    pub fn check_rate_limit(&self, client_id: &str) -> bool {
        let now_ms = current_time_ms();
        let mut guard = match self.inner.lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        let limit = guard.rate_limit_per_min;
        let window = guard
            .client_windows
            .entry(client_id.to_string())
            .or_default();
        while let Some(&oldest) = window.front() {
            if now_ms - oldest > 60_000 {
                window.pop_front();
            } else {
                break;
            }
        }
        if window.len() >= limit {
            return false;
        }
        window.push_back(now_ms);
        true
    }

    /// Append a structured audit entry (retains most recent 100 entries).
    pub fn record_audit(&self, action: &str, detail: &str, status: &str) {
        let now_ms = current_time_ms();
        if let Ok(mut guard) = self.inner.lock() {
            if guard.audit_log.len() >= 100 {
                guard.audit_log.pop_front();
            }
            guard.audit_log.push_back(AuditEntry {
                timestamp_ms: now_ms,
                action: action.to_string(),
                detail: detail.to_string(),
                status: status.to_string(),
            });
        }
    }

    /// Retrieve recent audit entries newest-first.
    pub fn list_audit(&self) -> Vec<AuditEntry> {
        match self.inner.lock() {
            Ok(g) => g.audit_log.iter().rev().cloned().collect(),
            Err(_) => Vec::new(),
        }
    }
}

/// Validate a metric or tag key identifier (`[a-zA-Z0-9_.:/-]`, length 1..=128).
pub fn validate_identifier(ident: &str) -> Result<(), String> {
    let trimmed = ident.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("identifier must be between 1 and 128 characters".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | ':' | '/'))
    {
        return Err(format!("invalid characters in identifier '{}'", trimmed));
    }
    Ok(())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn current_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(1_700_000_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_auth_and_rate_limiter() {
        let sec = SecurityManager::new(Some("secret-token-123".to_string()), 3);
        assert!(sec.requires_auth());
        assert!(!sec.verify_token(None));
        assert!(!sec.verify_token(Some("wrong")));
        assert!(sec.verify_token(Some("secret-token-123")));
        assert!(sec.verify_token(Some("Bearer secret-token-123")));

        assert!(sec.check_rate_limit("127.0.0.1"));
        assert!(sec.check_rate_limit("127.0.0.1"));
        assert!(sec.check_rate_limit("127.0.0.1"));
        assert!(!sec.check_rate_limit("127.0.0.1"));
    }

    #[test]
    fn test_identifier_validation() {
        assert!(validate_identifier("cpu.usage_pct").is_ok());
        assert!(validate_identifier("http:requests/sec").is_ok());
        assert!(validate_identifier("").is_err());
        assert!(validate_identifier("bad metric$name").is_err());
    }
}
