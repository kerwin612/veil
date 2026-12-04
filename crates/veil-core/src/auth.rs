//! Argon2id password hashing, verification, and unlock attempt throttling.

use argon2::{
    Argon2,
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString, rand_core::OsRng},
};
use std::time::{Duration, Instant};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AuthError {
    #[error("password cannot be empty")]
    EmptyPassword,
    #[error("password hash failed: {0}")]
    HashFailed(String),
    #[error("no lock password configured; run `veil passwd` first")]
    NotConfigured,
}

/// Hash a plaintext password with Argon2id and a fresh cryptographic salt.
pub fn hash_password(password: &str) -> Result<String, AuthError> {
    if password.is_empty() {
        return Err(AuthError::EmptyPassword);
    }
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| AuthError::HashFailed(e.to_string()))
}

/// Verify a plaintext password against a stored PHC Argon2id hash.
pub fn verify_password(password: &str, phc_hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(phc_hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Result of checking an unlock attempt against the gatekeeper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockVerdict {
    Accepted,
    Rejected {
        attempts: u32,
        cooldown_ms: u64,
    },
    /// Exceeded configured max failures; caller should trigger OS hard lock.
    TriggerHardLock {
        attempts: u32,
    },
    CooldownActive {
        remaining_ms: u64,
    },
    NotConfigured,
}

/// Tracks failed unlock attempts and enforces cooldown / hard-lock escalation.
#[derive(Debug)]
pub struct AuthGate {
    failed_attempts: u32,
    cooldown_until: Option<Instant>,
    base_cooldown_ms: u64,
    max_attempts_before_hard_lock: u32,
}

impl AuthGate {
    pub fn new(base_cooldown_ms: u64, max_attempts_before_hard_lock: u32) -> Self {
        Self {
            failed_attempts: 0,
            cooldown_until: None,
            base_cooldown_ms,
            max_attempts_before_hard_lock,
        }
    }

    pub fn reset(&mut self) {
        self.failed_attempts = 0;
        self.cooldown_until = None;
    }

    pub fn failed_attempts(&self) -> u32 {
        self.failed_attempts
    }

    pub fn attempt(&mut self, password: &str, phc_hash: Option<&str>) -> UnlockVerdict {
        let Some(hash) = phc_hash else {
            return UnlockVerdict::NotConfigured;
        };

        let now = Instant::now();
        if let Some(until) = self.cooldown_until {
            if now < until {
                let remaining_ms = until.saturating_duration_since(now).as_millis() as u64;
                return UnlockVerdict::CooldownActive { remaining_ms };
            }
        }

        if verify_password(password, hash) {
            self.reset();
            return UnlockVerdict::Accepted;
        }

        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.max_attempts_before_hard_lock > 0
            && self.failed_attempts >= self.max_attempts_before_hard_lock
        {
            return UnlockVerdict::TriggerHardLock {
                attempts: self.failed_attempts,
            };
        }

        // Exponential backoff capped at 10 seconds.
        let shift = (self.failed_attempts.saturating_sub(1)).min(4);
        let cooldown_ms = self
            .base_cooldown_ms
            .saturating_mul(1u64 << shift)
            .min(10_000);
        self.cooldown_until = Some(now + Duration::from_millis(cooldown_ms));

        UnlockVerdict::Rejected {
            attempts: self.failed_attempts,
            cooldown_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argon2_hash_and_verify() {
        let hash = hash_password("s3cr3t-veil").expect("hash");
        assert!(verify_password("s3cr3t-veil", &hash));
        assert!(!verify_password("wrong", &hash));
    }

    #[test]
    fn auth_gate_escalates_to_hard_lock() {
        let hash = hash_password("pass1234").expect("hash");
        let mut gate = AuthGate::new(0, 3);
        assert!(matches!(
            gate.attempt("bad1", Some(&hash)),
            UnlockVerdict::Rejected { attempts: 1, .. }
        ));
        assert!(matches!(
            gate.attempt("bad2", Some(&hash)),
            UnlockVerdict::Rejected { attempts: 2, .. }
        ));
        assert!(matches!(
            gate.attempt("bad3", Some(&hash)),
            UnlockVerdict::TriggerHardLock { attempts: 3 }
        ));
    }
}
