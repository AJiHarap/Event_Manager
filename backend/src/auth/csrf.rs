use axum::http::HeaderMap;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::rngs::OsRng;
use rand::RngCore;
use subtle::ConstantTimeEq;
use tower_sessions::Session;

use crate::auth::SESSION_CSRF_KEY;
use crate::error::AppError;

pub const CSRF_HEADER_NAME: &str = "x-csrf-token";

pub fn generate_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

pub async fn ensure_session_csrf_token(session: &Session) -> Result<String, AppError> {
    if let Ok(Some(existing)) = session.get::<String>(SESSION_CSRF_KEY).await {
        if existing.len() >= 32 {
            return Ok(existing);
        }
    }
    let token = generate_token();
    session
        .insert(SESSION_CSRF_KEY, token.clone())
        .await
        .map_err(|_| AppError::internal_msg("failed to store csrf token"))?;
    Ok(token)
}

pub async fn rotate_session_csrf_token(session: &Session) -> Result<String, AppError> {
    let token = generate_token();
    session
        .insert(SESSION_CSRF_KEY, token.clone())
        .await
        .map_err(|_| AppError::internal_msg("failed to rotate csrf token"))?;
    Ok(token)
}

pub async fn verify_csrf_header(session: &Session, headers: &HeaderMap) -> Result<(), AppError> {
    let expected = session
        .get::<String>(SESSION_CSRF_KEY)
        .await
        .map_err(|_| AppError::internal_msg("failed to read csrf token"))?
        .ok_or_else(|| AppError::Forbidden("Token CSRF tidak ditemukan di sesi".to_string()))?;

    let provided = headers
        .get(CSRF_HEADER_NAME)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| AppError::Forbidden("Header X-CSRF-Token wajib diisi".to_string()))?;

    let is_match: bool = expected.as_bytes().ct_eq(provided.as_bytes()).into();
    if !is_match {
        return Err(AppError::Forbidden("Token CSRF tidak valid".to_string()));
    }
    Ok(())
}
