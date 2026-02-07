use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    extract::State,
    http::{header, HeaderMap, Request, StatusCode},
    middleware::Next,
    response::Response,
};
use chrono::{Duration as ChronoDuration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::{config::AppConfig, error::AppError, AppState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: i64,
    pub username: String,
    pub role: String,
    pub exp: usize,
}

#[derive(Debug, Clone)]
pub struct AuthUser {
    pub id: i64,
    pub username: String,
    pub role: String,
}

#[derive(Clone)]
pub struct AuthService {
    encoding: EncodingKey,
    decoding: DecodingKey,
    ttl_hours: i64,
}

impl AuthService {
    pub fn new(cfg: &AppConfig) -> Self {
        Self {
            encoding: EncodingKey::from_secret(cfg.jwt_secret.as_bytes()),
            decoding: DecodingKey::from_secret(cfg.jwt_secret.as_bytes()),
            ttl_hours: cfg.jwt_ttl_hours,
        }
    }

    pub fn hash_password(&self, plain: &str) -> Result<String, AppError> {
        let salt = SaltString::generate(&mut OsRng);
        let argon = Argon2::default();
        argon
            .hash_password(plain.as_bytes(), &salt)
            .map(|p| p.to_string())
            .map_err(|e| AppError::internal(format!("hash password failed: {e}")))
    }

    pub fn verify_password(&self, hashed: &str, plain: &str) -> bool {
        let Ok(parsed) = PasswordHash::new(hashed) else {
            return false;
        };
        Argon2::default()
            .verify_password(plain.as_bytes(), &parsed)
            .is_ok()
    }

    pub fn issue_token(
        &self,
        user_id: i64,
        username: &str,
        role: &str,
    ) -> Result<(String, chrono::DateTime<Utc>), AppError> {
        let expires_at = Utc::now() + ChronoDuration::hours(self.ttl_hours);
        let claims = Claims {
            sub: user_id,
            username: username.to_string(),
            role: role.to_string(),
            exp: expires_at.timestamp() as usize,
        };
        let token = encode(&Header::default(), &claims, &self.encoding)
            .map_err(|e| AppError::internal(format!("token encode failed: {e}")))?;
        Ok((token, expires_at))
    }

    pub fn decode_token(&self, token: &str) -> Result<AuthUser, AppError> {
        let mut validation = Validation::default();
        validation.validate_exp = true;
        let data = decode::<Claims>(token, &self.decoding, &validation)
            .map_err(|_| AppError::Unauthorized)?;
        Ok(AuthUser {
            id: data.claims.sub,
            username: data.claims.username,
            role: data.claims.role,
        })
    }

    pub fn bearer(headers: &HeaderMap) -> Option<String> {
        let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
        raw.strip_prefix("Bearer ").map(|s| s.to_string())
    }
}

#[derive(Clone)]
pub struct LoginRateLimiter {
    attempts: Arc<Mutex<HashMap<String, AttemptState>>>,
    max_attempts: u32,
    window: Duration,
    lockout: Duration,
}

#[derive(Debug, Clone)]
struct AttemptState {
    count: u32,
    first_seen: Instant,
    locked_until: Option<Instant>,
}

impl LoginRateLimiter {
    pub fn new(max_attempts: u32, window: Duration, lockout: Duration) -> Self {
        Self {
            attempts: Arc::new(Mutex::new(HashMap::new())),
            max_attempts,
            window,
            lockout,
        }
    }

    pub fn check_allowed(&self, key: &str) -> bool {
        let mut map = self.attempts.lock();
        let now = Instant::now();
        let Some(state) = map.get_mut(key) else {
            return true;
        };

        if let Some(until) = state.locked_until {
            if now < until {
                return false;
            }
            state.locked_until = None;
            state.count = 0;
            state.first_seen = now;
            return true;
        }

        if now.duration_since(state.first_seen) > self.window {
            state.count = 0;
            state.first_seen = now;
        }
        true
    }

    pub fn register_failure(&self, key: &str) {
        let mut map = self.attempts.lock();
        let now = Instant::now();
        let state = map.entry(key.to_string()).or_insert(AttemptState {
            count: 0,
            first_seen: now,
            locked_until: None,
        });

        if now.duration_since(state.first_seen) > self.window {
            state.count = 0;
            state.first_seen = now;
        }

        state.count += 1;
        if state.count >= self.max_attempts {
            state.locked_until = Some(now + self.lockout);
        }
    }

    pub fn register_success(&self, key: &str) {
        self.attempts.lock().remove(key);
    }
}

pub async fn auth_middleware(
    State(state): State<AppState>,
    mut req: Request<axum::body::Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    let Some(token) = AuthService::bearer(req.headers()) else {
        return Err(StatusCode::UNAUTHORIZED);
    };
    let user = state
        .auth
        .decode_token(&token)
        .map_err(|_| StatusCode::UNAUTHORIZED)?;

    if user.role != "admin" {
        return Err(StatusCode::FORBIDDEN);
    }

    req.extensions_mut().insert(user);
    Ok(next.run(req).await)
}

pub fn auth_user_from_req(req: &Request<axum::body::Body>) -> Result<AuthUser, AppError> {
    req.extensions()
        .get::<AuthUser>()
        .cloned()
        .ok_or(AppError::Unauthorized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;

    #[test]
    fn password_roundtrip() {
        let cfg = AppConfig::from_env();
        let svc = AuthService::new(&cfg);
        let hash = svc.hash_password("hunter2").unwrap();
        assert!(svc.verify_password(&hash, "hunter2"));
        assert!(!svc.verify_password(&hash, "wrong"));
    }

    #[test]
    fn limiter_locks_after_threshold() {
        let limiter = LoginRateLimiter::new(3, Duration::from_secs(60), Duration::from_secs(60));
        let key = "127.0.0.1:alice";
        assert!(limiter.check_allowed(key));
        limiter.register_failure(key);
        limiter.register_failure(key);
        limiter.register_failure(key);
        assert!(!limiter.check_allowed(key));
    }
}
