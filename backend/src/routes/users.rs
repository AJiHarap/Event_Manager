use axum::extract::{Path, Query, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, QueryBuilder};
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::csrf::verify_csrf_header;
use crate::auth::{hash_password, validate_username, Role};
use crate::error::AppError;
use crate::middleware::extract_client_ip;
use crate::routes::audit::write_audit_log;
use crate::routes::auth::{require_super_admin, AuthSession};
use crate::AppState;

#[derive(Deserialize)]
pub struct ListUsersQuery {
    pub search: Option<String>,
    pub role: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
}

#[derive(Serialize)]
pub struct UserListItem {
    pub id: Uuid,
    pub username: String,
    pub email: Option<String>,
    pub full_name: String,
    pub role: Role,
    pub totp_enabled: bool,
    pub is_active: bool,
    pub last_login_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub assigned_event_ids: Vec<Uuid>,
}

#[derive(FromRow)]
struct UserListRow {
    id: Uuid,
    username: String,
    email: Option<String>,
    full_name: String,
    role_name: String,
    totp_enabled: bool,
    is_active: bool,
    last_login_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

pub async fn list_users(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Query(query): Query<ListUsersQuery>,
) -> Result<Json<Vec<UserListItem>>, AppError> {
    let _admin = require_super_admin(&auth_session, &session).await?;

    // Strict whitelist for dynamic ORDER BY column & direction.
    let sort_col = match query.sort.as_deref() {
        Some("username") => "u.username",
        Some("full_name") => "u.full_name",
        Some("role") => "r.name",
        Some("last_login_at") => "u.last_login_at",
        _ => "u.created_at",
    };
    let sort_dir = match query.dir.as_deref() {
        Some(d) if d.eq_ignore_ascii_case("asc") => "ASC",
        _ => "DESC",
    };

    let mut qb = QueryBuilder::new(
        r#"
        SELECT u.id, u.username, u.email, u.full_name, r.name AS role_name,
               u.totp_enabled, u.is_active, u.last_login_at, u.created_at
        FROM users u
        JOIN roles r ON r.id = u.role_id
        WHERE 1=1
        "#,
    );

    if let Some(search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if search.len() > 100 {
            return Err(AppError::BadRequest("Kata kunci pencarian terlalu panjang".to_string()));
        }
        let pattern = format!("%{}%", search.to_ascii_lowercase());
        qb.push(" AND (lower(u.username) LIKE ")
            .push_bind(pattern.clone())
            .push(" OR lower(u.full_name) LIKE ")
            .push_bind(pattern)
            .push(")");
    }

    if let Some(role_raw) = query.role.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let Some(role) = Role::from_name(role_raw) else {
            return Err(AppError::BadRequest("Filter peran tidak valid".to_string()));
        };
        qb.push(" AND u.role_id = ").push_bind(role.id());
    }

    qb.push(" ORDER BY ").push(sort_col).push(" ").push(sort_dir).push(" LIMIT 200");

    let rows: Vec<UserListRow> = qb.build_query_as().fetch_all(&state.pool).await?;

    let mut result = Vec::with_capacity(rows.len());
    for row in rows {
        let role = Role::from_name(&row.role_name)
            .ok_or_else(|| AppError::internal_msg("unknown role name in DB"))?;
        let assigned_event_ids: Vec<Uuid> = sqlx::query_scalar(
            "SELECT event_id FROM event_users WHERE user_id = $1 ORDER BY assigned_at DESC",
        )
        .bind(row.id)
        .fetch_all(&state.pool)
        .await?;

        result.push(UserListItem {
            id: row.id,
            username: row.username,
            email: row.email,
            full_name: row.full_name,
            role,
            totp_enabled: row.totp_enabled,
            is_active: row.is_active,
            last_login_at: row.last_login_at,
            created_at: row.created_at,
            assigned_event_ids,
        });
    }

    Ok(Json(result))
}

#[derive(Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub email: Option<String>,
    pub full_name: String,
    pub password: String,
    pub role: Role,
    #[serde(default)]
    pub event_ids: Vec<Uuid>,
}

pub async fn create_user(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<CreateUserRequest>,
) -> Result<(StatusCode, Json<UserListItem>), AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let actor = require_super_admin(&auth_session, &session).await?;

    if payload.role == Role::SuperAdmin {
        return Err(AppError::Forbidden(
            "Akun super_admin hanya dapat dibuat melalui CLI bootstrap".to_string(),
        ));
    }

    let username = validate_username(&payload.username)?;
    let full_name = payload.full_name.trim().to_string();
    if full_name.is_empty() || full_name.chars().count() > 120 {
        return Err(AppError::BadRequest(
            "Nama lengkap wajib diisi (maks 120 karakter)".to_string(),
        ));
    }

    let email = payload
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(ref e) = email {
        if !e.contains('@') || e.len() > 254 {
            return Err(AppError::BadRequest("Format email tidak valid".to_string()));
        }
    }

    let password_hash = hash_password(&payload.password)?;

    let mut tx = state.pool.begin().await?;
    let user_row: (Uuid, DateTime<Utc>) = sqlx::query_as(
        r#"
        INSERT INTO users (role_id, username, email, full_name, password_hash, must_change_pw)
        VALUES ($1, $2, $3, $4, $5, TRUE)
        RETURNING id, created_at
        "#,
    )
    .bind(payload.role.id())
    .bind(&username)
    .bind(&email)
    .bind(&full_name)
    .bind(&password_hash)
    .fetch_one(&mut *tx)
    .await?;

    let mut unique_events = payload.event_ids;
    unique_events.sort_unstable();
    unique_events.dedup();
    for event_id in &unique_events {
        sqlx::query(
            "INSERT INTO event_users (event_id, user_id, assigned_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        )
        .bind(event_id)
        .bind(user_row.0)
        .bind(actor.id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(actor.id),
        None,
        "user.create",
        "user",
        Some(&user_row.0.to_string()),
        Some(ip),
        json!({ "username": username, "role": payload.role.as_str(), "event_count": unique_events.len() }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(UserListItem {
            id: user_row.0,
            username,
            email,
            full_name,
            role: payload.role,
            totp_enabled: false,
            is_active: true,
            last_login_at: None,
            created_at: user_row.1,
            assigned_event_ids: unique_events,
        }),
    ))
}

#[derive(Deserialize)]
pub struct UpdateUserRequest {
    pub full_name: Option<String>,
    pub email: Option<String>,
    pub is_active: Option<bool>,
    pub reset_2fa: Option<bool>,
}

pub async fn update_user(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(target_id): Path<Uuid>,
    Json(payload): Json<UpdateUserRequest>,
) -> Result<Json<UserListItem>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let actor = require_super_admin(&auth_session, &session).await?;

    if target_id == actor.id && payload.is_active == Some(false) {
        return Err(AppError::BadRequest(
            "Tidak dapat menonaktifkan akun sendiri".to_string(),
        ));
    }

    let mut tx = state.pool.begin().await?;
    let existing: Option<(Uuid, String, Option<String>, String, i16, bool, bool, Option<DateTime<Utc>>, DateTime<Utc>)> =
        sqlx::query_as(
            r#"
            SELECT id, username, email, full_name, role_id, totp_enabled, is_active, last_login_at, created_at
            FROM users WHERE id = $1 FOR UPDATE
            "#,
        )
        .bind(target_id)
        .fetch_optional(&mut *tx)
        .await?;

    let Some(row) = existing else {
        return Err(AppError::NotFound("Pengguna tidak ditemukan".to_string()));
    };

    let new_full_name = match payload.full_name {
        Some(ref name) => {
            let trimmed = name.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 120 {
                return Err(AppError::BadRequest("Nama lengkap tidak valid".to_string()));
            }
            trimmed.to_string()
        }
        None => row.3.clone(),
    };

    let new_email = match payload.email {
        Some(ref e) => {
            let trimmed = e.trim().to_ascii_lowercase();
            if trimmed.is_empty() {
                None
            } else if !trimmed.contains('@') || trimmed.len() > 254 {
                return Err(AppError::BadRequest("Format email tidak valid".to_string()));
            } else {
                Some(trimmed)
            }
        }
        None => row.2.clone(),
    };

    let new_active = payload.is_active.unwrap_or(row.6);
    let reset_2fa = payload.reset_2fa.unwrap_or(false);
    let new_totp_enabled = if reset_2fa { false } else { row.5 };

    if reset_2fa {
        sqlx::query(
            r#"
            UPDATE users
            SET full_name = $1, email = $2, is_active = $3,
                totp_enabled = FALSE, totp_secret_enc = NULL, updated_at = now()
            WHERE id = $4
            "#,
        )
        .bind(&new_full_name)
        .bind(&new_email)
        .bind(new_active)
        .bind(target_id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            r#"
            UPDATE users
            SET full_name = $1, email = $2, is_active = $3, updated_at = now()
            WHERE id = $4
            "#,
        )
        .bind(&new_full_name)
        .bind(&new_email)
        .bind(new_active)
        .bind(target_id)
        .execute(&mut *tx)
        .await?;
    }

    let assigned_event_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT event_id FROM event_users WHERE user_id = $1 ORDER BY assigned_at DESC",
    )
    .bind(target_id)
    .fetch_all(&mut *tx)
    .await?;

    tx.commit().await?;

    let role = Role::from_id(row.4).ok_or_else(|| AppError::internal_msg("unknown role_id"))?;

    write_audit_log(
        &state.pool,
        Some(actor.id),
        None,
        "user.update",
        "user",
        Some(&target_id.to_string()),
        Some(ip),
        json!({ "is_active": new_active, "reset_2fa": reset_2fa }),
    )
    .await;

    Ok(Json(UserListItem {
        id: row.0,
        username: row.1,
        email: new_email,
        full_name: new_full_name,
        role,
        totp_enabled: new_totp_enabled,
        is_active: new_active,
        last_login_at: row.7,
        created_at: row.8,
        assigned_event_ids,
    }))
}

#[derive(Serialize, Deserialize)]
pub struct AssignEventsRequest {
    pub event_ids: Vec<Uuid>,
}

pub async fn replace_user_events(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(target_id): Path<Uuid>,
    Json(payload): Json<AssignEventsRequest>,
) -> Result<Json<AssignEventsRequest>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let actor = require_super_admin(&auth_session, &session).await?;

    let mut unique_events = payload.event_ids;
    unique_events.sort_unstable();
    unique_events.dedup();

    let mut tx = state.pool.begin().await?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM users WHERE id = $1 FOR UPDATE")
        .bind(target_id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound("Pengguna tidak ditemukan".to_string()));
    }

    sqlx::query("DELETE FROM event_users WHERE user_id = $1")
        .bind(target_id)
        .execute(&mut *tx)
        .await?;

    for event_id in &unique_events {
        sqlx::query(
            "INSERT INTO event_users (event_id, user_id, assigned_by) VALUES ($1, $2, $3)",
        )
        .bind(event_id)
        .bind(target_id)
        .bind(actor.id)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(actor.id),
        None,
        "user.assign_events",
        "user",
        Some(&target_id.to_string()),
        Some(ip),
        json!({ "event_count": unique_events.len() }),
    )
    .await;

    Ok(Json(AssignEventsRequest {
        event_ids: unique_events,
    }))
}
