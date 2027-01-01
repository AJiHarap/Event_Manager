pub mod backend;
pub mod csrf;
pub mod totp;

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::AppError;

pub const ROLE_SUPER_ADMIN: i16 = 1;
pub const ROLE_ADMIN: i16 = 2;
pub const ROLE_STAFF: i16 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    SuperAdmin,
    Admin,
    Staff,
}

impl Role {
    pub fn from_id(id: i16) -> Option<Self> {
        match id {
            ROLE_SUPER_ADMIN => Some(Self::SuperAdmin),
            ROLE_ADMIN => Some(Self::Admin),
            ROLE_STAFF => Some(Self::Staff),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "super_admin" => Some(Self::SuperAdmin),
            "admin" => Some(Self::Admin),
            "staff" => Some(Self::Staff),
            _ => None,
        }
    }

    pub fn id(self) -> i16 {
        match self {
            Self::SuperAdmin => ROLE_SUPER_ADMIN,
            Self::Admin => ROLE_ADMIN,
            Self::Staff => ROLE_STAFF,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::SuperAdmin => "super_admin",
            Self::Admin => "admin",
            Self::Staff => "staff",
        }
    }

    pub fn requires_2fa(self) -> bool {
        matches!(self, Self::SuperAdmin | Self::Admin)
    }
}

#[derive(Clone, Debug)]
pub struct AuthenticatedUser {
    pub id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub full_name: String,
    pub role: Role,
    pub password_hash: String,
    pub totp_enabled: bool,
    pub must_change_pw: bool,
    pub is_active: bool,
}

impl axum_login::AuthUser for AuthenticatedUser {
    type Id = Uuid;

    fn id(&self) -> Self::Id {
        self.id
    }

    fn session_auth_hash(&self) -> &[u8] {
        // Rotating password invalidates existing sessions automatically.
        self.password_hash.as_bytes()
    }
}

pub fn hash_password(plain: &str) -> Result<String, AppError> {
    validate_password_policy(plain)?;
    let salt = SaltString::generate(&mut OsRng);
    let params = Params::new(19 * 1024, 2, 1, None)
        .map_err(|_| AppError::internal_msg("invalid argon2 params"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    argon2
        .hash_password(plain.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|_| AppError::internal_msg("argon2 hash failed"))
}

pub fn verify_password(plain: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(plain.as_bytes(), &parsed)
        .is_ok()
}

pub fn validate_password_policy(plain: &str) -> Result<(), AppError> {
    if plain.chars().count() < 12 {
        return Err(AppError::BadRequest(
            "Kata sandi minimal 12 karakter".to_string(),
        ));
    }
    if plain.len() > 128 {
        return Err(AppError::BadRequest(
            "Kata sandi maksimal 128 byte".to_string(),
        ));
    }
    let has_upper = plain.chars().any(|c| c.is_ascii_uppercase());
    let has_lower = plain.chars().any(|c| c.is_ascii_lowercase());
    let has_digit = plain.chars().any(|c| c.is_ascii_digit());
    if !(has_upper && has_lower && has_digit) {
        return Err(AppError::BadRequest(
            "Kata sandi wajib mengandung huruf besar, huruf kecil, dan angka".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_username(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let len = trimmed.len();
    if !(3..=64).contains(&len) {
        return Err(AppError::BadRequest(
            "Username harus 3–64 karakter".to_string(),
        ));
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.' || b == b'-')
    {
        return Err(AppError::BadRequest(
            "Username hanya boleh huruf kecil, angka, titik, garis bawah, atau strip".to_string(),
        ));
    }
    Ok(trimmed)
}

pub const SESSION_MFA_VERIFIED_KEY: &str = "mfa_verified";
pub const SESSION_CSRF_KEY: &str = "csrf_token";
pub const SESSION_PENDING_TOTP_SECRET_KEY: &str = "pending_totp_secret_enc";
