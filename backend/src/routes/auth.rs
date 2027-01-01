use axum::extract::State;
use axum::http::{Extensions, HeaderMap};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::backend::{Credentials, PgAuthBackend};
use crate::auth::csrf::{ensure_session_csrf_token, rotate_session_csrf_token, verify_csrf_header};
use crate::auth::totp::{
    build_setup_payload, decode_b64, decrypt_secret, encode_b64, encrypt_secret,
    generate_secret_bytes, verify_code,
};
use crate::auth::{
    hash_password, verify_password, AuthenticatedUser, Role, SESSION_MFA_VERIFIED_KEY,
    SESSION_PENDING_TOTP_SECRET_KEY,
};
use crate::error::AppError;
use crate::middleware::extract_client_ip;
use crate::routes::audit::write_audit_log;
use crate::AppState;

pub type AuthSession = axum_login::AuthSession<PgAuthBackend>;

#[derive(Serialize)]
pub struct MeResponse {
    pub id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub full_name: String,
    pub role: Role,
    pub totp_enabled: bool,
    pub mfa_verified: bool,
    pub mfa_setup_required: bool,
    pub must_change_pw: bool,
    pub csrf_token: String,
    pub assigned_event_ids: Vec<Uuid>,
}

async fn is_mfa_verified(session: &Session) -> bool {
    session
        .get::<bool>(SESSION_MFA_VERIFIED_KEY)
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

async fn build_me_response(
    state: &AppState,
    user: &AuthenticatedUser,
    session: &Session,
) -> Result<MeResponse, AppError> {
    let mfa_verified = is_mfa_verified(session).await;
    let csrf_token = ensure_session_csrf_token(session).await?;
    let assigned_event_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT event_id FROM event_users WHERE user_id = $1 ORDER BY assigned_at DESC",
    )
    .bind(user.id)
    .fetch_all(&state.pool)
    .await?;

    let mfa_setup_required = user.role.requires_2fa() && !user.totp_enabled;

    Ok(MeResponse {
        id: user.id,
        username: user.username.clone(),
        email: user.email.clone(),
        full_name: user.full_name.clone(),
        role: user.role,
        totp_enabled: user.totp_enabled,
        mfa_verified: if user.role.requires_2fa() {
            mfa_verified
        } else {
            true
        },
        mfa_setup_required,
        must_change_pw: user.must_change_pw,
        csrf_token,
        assigned_event_ids,
    })
}

pub async fn require_session_user(auth_session: &AuthSession) -> Result<AuthenticatedUser, AppError> {
    auth_session
        .user()
        .await
        .ok_or_else(|| AppError::Unauthorized("Silakan masuk terlebih dahulu".to_string()))
}

pub async fn require_full_auth(
    auth_session: &AuthSession,
    session: &Session,
) -> Result<AuthenticatedUser, AppError> {
    let user = require_session_user(auth_session).await?;
    if user.role.requires_2fa() && !is_mfa_verified(session).await {
        return Err(AppError::Forbidden(
            "Verifikasi 2FA wajib diselesaikan terlebih dahulu".to_string(),
        ));
    }
    Ok(user)
}

pub async fn require_super_admin(
    auth_session: &AuthSession,
    session: &Session,
) -> Result<AuthenticatedUser, AppError> {
    let user = require_full_auth(auth_session, session).await?;
    if user.role != Role::SuperAdmin {
        return Err(AppError::Forbidden(
            "Akses khusus Super Admin".to_string(),
        ));
    }
    Ok(user)
}

#[derive(Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

pub async fn login(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<LoginRequest>,
) -> Result<Json<MeResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    state
        .rate_limiter
        .check(
            "login",
            ip,
            state.config.rate_limit_login_per_min,
            Duration::from_secs(60),
        )
        .await?;

    let username = payload.username.trim().to_ascii_lowercase();
    if username.is_empty() || payload.password.is_empty() || username.len() > 64 || payload.password.len() > 128 {
        return Err(AppError::BadRequest(
            "Username atau kata sandi tidak valid".to_string(),
        ));
    }

    let user = auth_session
        .authenticate(Credentials {
            username: username.clone(),
            password: payload.password,
        })
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "auth backend error");
            AppError::internal_msg("authentication backend failed")
        })?;

    let Some(user) = user else {
        write_audit_log(
            &state.pool,
            None,
            None,
            "auth.login_failed",
            "user",
            None,
            Some(ip),
            json!({ "username": username }),
        )
        .await;
        return Err(AppError::Unauthorized(
            "Username atau kata sandi salah".to_string(),
        ));
    };

    // Cycle session ID on login to prevent session fixation.
    session
        .cycle_id()
        .await
        .map_err(|_| AppError::internal_msg("failed to cycle session id"))?;

    auth_session
        .login(&user)
        .await
        .map_err(|_| AppError::internal_msg("failed to establish login session"))?;

    let mfa_verified = !user.role.requires_2fa();
    session
        .insert(SESSION_MFA_VERIFIED_KEY, mfa_verified)
        .await
        .map_err(|_| AppError::internal_msg("failed to store mfa state"))?;
    let _ = session.remove::<String>(SESSION_PENDING_TOTP_SECRET_KEY).await;
    let _ = rotate_session_csrf_token(&session).await?;

    let _ = sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
        .bind(user.id)
        .execute(&state.pool)
        .await;

    write_audit_log(
        &state.pool,
        Some(user.id),
        None,
        "auth.login",
        "user",
        Some(&user.id.to_string()),
        Some(ip),
        json!({ "role": user.role.as_str(), "mfa_pending": !mfa_verified }),
    )
    .await;

    Ok(Json(build_me_response(&state, &user, &session).await?))
}

pub async fn me(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
) -> Result<Json<MeResponse>, AppError> {
    let user = require_session_user(&auth_session).await?;
    Ok(Json(build_me_response(&state, &user, &session).await?))
}

#[derive(Serialize)]
pub struct TotpSetupResponse {
    pub manual_secret: String,
    pub otpauth_uri: String,
    pub qr_svg: String,
}

pub async fn totp_setup(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Json<TotpSetupResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    state
        .rate_limiter
        .check(
            "totp",
            ip,
            state.config.rate_limit_totp_per_min,
            Duration::from_secs(60),
        )
        .await?;

    verify_csrf_header(&session, &headers).await?;
    let user = require_session_user(&auth_session).await?;

    if user.totp_enabled {
        return Err(AppError::Conflict(
            "2FA sudah aktif untuk akun ini".to_string(),
        ));
    }

    let secret = generate_secret_bytes();
    let enc = encrypt_secret(&state.config.totp_enc_key, &secret)?;
    session
        .insert(SESSION_PENDING_TOTP_SECRET_KEY, encode_b64(&enc))
        .await
        .map_err(|_| AppError::internal_msg("failed to store pending totp secret"))?;

    let payload = build_setup_payload(&secret, &user.username)?;

    Ok(Json(TotpSetupResponse {
        manual_secret: payload.manual_secret_base32,
        otpauth_uri: payload.otpauth_uri,
        qr_svg: payload.qr_svg,
    }))
}

#[derive(Deserialize)]
pub struct TotpCodeRequest {
    pub code: String,
}

pub async fn totp_confirm(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<TotpCodeRequest>,
) -> Result<Json<MeResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    state
        .rate_limiter
        .check(
            "totp",
            ip,
            state.config.rate_limit_totp_per_min,
            Duration::from_secs(60),
        )
        .await?;

    verify_csrf_header(&session, &headers).await?;
    let mut user = require_session_user(&auth_session).await?;

    if user.totp_enabled {
        return Err(AppError::Conflict(
            "2FA sudah aktif untuk akun ini".to_string(),
        ));
    }

    let enc_b64 = session
        .get::<String>(SESSION_PENDING_TOTP_SECRET_KEY)
        .await
        .map_err(|_| AppError::internal_msg("failed to read pending totp"))?
        .ok_or_else(|| {
            AppError::BadRequest("Sesi aktivasi 2FA belum dimulai. Muat ulang halaman setup.".to_string())
        })?;
    let enc = decode_b64(&enc_b64)?;
    let secret = decrypt_secret(&state.config.totp_enc_key, &enc)?;

    if !verify_code(&secret, &user.username, &payload.code)? {
        return Err(AppError::Unauthorized(
            "Kode 2FA tidak valid".to_string(),
        ));
    }

    sqlx::query(
        "UPDATE users SET totp_secret_enc = $1, totp_enabled = TRUE, updated_at = now() WHERE id = $2",
    )
    .bind(&enc)
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    user.totp_enabled = true;
    session
        .insert(SESSION_MFA_VERIFIED_KEY, true)
        .await
        .map_err(|_| AppError::internal_msg("failed to store mfa verified flag"))?;
    let _ = session.remove::<String>(SESSION_PENDING_TOTP_SECRET_KEY).await;

    write_audit_log(
        &state.pool,
        Some(user.id),
        None,
        "auth.totp_enabled",
        "user",
        Some(&user.id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(build_me_response(&state, &user, &session).await?))
}

pub async fn totp_verify(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<TotpCodeRequest>,
) -> Result<Json<MeResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    state
        .rate_limiter
        .check(
            "totp",
            ip,
            state.config.rate_limit_totp_per_min,
            Duration::from_secs(60),
        )
        .await?;

    verify_csrf_header(&session, &headers).await?;
    let user = require_session_user(&auth_session).await?;

    if !user.totp_enabled {
        return Err(AppError::BadRequest(
            "2FA belum diaktifkan. Silakan selesaikan setup 2FA.".to_string(),
        ));
    }

    let enc: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT totp_secret_enc FROM users WHERE id = $1")
            .bind(user.id)
            .fetch_one(&state.pool)
            .await?;
    let enc = enc.ok_or_else(|| AppError::internal_msg("totp_enabled true but secret missing"))?;
    let secret = decrypt_secret(&state.config.totp_enc_key, &enc)?;

    if !verify_code(&secret, &user.username, &payload.code)? {
        write_audit_log(
            &state.pool,
            Some(user.id),
            None,
            "auth.totp_failed",
            "user",
            Some(&user.id.to_string()),
            Some(ip),
            json!({}),
        )
        .await;
        return Err(AppError::Unauthorized(
            "Kode 2FA tidak valid".to_string(),
        ));
    }

    session
        .insert(SESSION_MFA_VERIFIED_KEY, true)
        .await
        .map_err(|_| AppError::internal_msg("failed to store mfa verified flag"))?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        None,
        "auth.totp_verified",
        "user",
        Some(&user.id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(build_me_response(&state, &user, &session).await?))
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    pub current_password: String,
    pub new_password: String,
}

pub async fn change_password(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<ChangePasswordRequest>,
) -> Result<Json<MeResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let mut user = require_full_auth(&auth_session, &session).await?;

    if !verify_password(&payload.current_password, &user.password_hash) {
        return Err(AppError::Unauthorized(
            "Kata sandi saat ini salah".to_string(),
        ));
    }

    let new_hash = hash_password(&payload.new_password)?;
    sqlx::query(
        "UPDATE users SET password_hash = $1, must_change_pw = FALSE, updated_at = now() WHERE id = $2",
    )
    .bind(&new_hash)
    .bind(user.id)
    .execute(&state.pool)
    .await?;

    user.password_hash = new_hash;
    user.must_change_pw = false;

    write_audit_log(
        &state.pool,
        Some(user.id),
        None,
        "auth.password_changed",
        "user",
        Some(&user.id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(build_me_response(&state, &user, &session).await?))
}

#[derive(Serialize)]
pub struct StatusOk {
    pub ok: bool,
}

pub async fn logout(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
) -> Result<Json<StatusOk>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let actor_id = auth_session.user().await.as_ref().map(|u| u.id);

    let _ = auth_session.logout().await;
    let _ = session.flush().await;

    write_audit_log(
        &state.pool,
        actor_id,
        None,
        "auth.logout",
        "user",
        actor_id.map(|id| id.to_string()).as_deref(),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(StatusOk { ok: true }))
}
