use axum::extract::{Path, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool};
use std::time::Duration;
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::csrf::verify_csrf_header;
use crate::auth::{AuthenticatedUser, Role};
use crate::error::AppError;
use crate::middleware::extract_client_ip;
use crate::routes::audit::write_audit_log;
use crate::routes::auth::{require_full_auth, AuthSession};
use crate::AppState;

/// Generates a short uppercase event code (e.g. "MT-8K4P2X").
pub fn generate_event_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 6];
    OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(9);
    out.push_str("MT-");
    for b in bytes {
        out.push(ALPHABET[(b as usize) % ALPHABET.len()] as char);
    }
    out
}

pub fn validate_event_code(raw: &str) -> Result<String, AppError> {
    let normalized = raw.trim().to_ascii_uppercase();
    let len = normalized.len();
    if !(3..=32).contains(&len) {
        return Err(AppError::BadRequest(
            "Kode event harus 3–32 karakter".to_string(),
        ));
    }
    if !normalized
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        return Err(AppError::BadRequest(
            "Kode event hanya boleh huruf, angka, strip, atau garis bawah".to_string(),
        ));
    }
    Ok(normalized)
}

/// Verifies user can view/read the given event.
/// super_admin can access all events; admin/staff must be assigned in event_users.
pub async fn require_event_access(
    pool: &PgPool,
    user: &AuthenticatedUser,
    event_id: Uuid,
) -> Result<(), AppError> {
    if user.role == Role::SuperAdmin {
        let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM events WHERE id = $1")
            .bind(event_id)
            .fetch_optional(pool)
            .await?;
        return if exists.is_some() {
            Ok(())
        } else {
            Err(AppError::NotFound("Event tidak ditemukan".to_string()))
        };
    }

    let assigned: Option<Uuid> = sqlx::query_scalar(
        "SELECT event_id FROM event_users WHERE event_id = $1 AND user_id = $2",
    )
    .bind(event_id)
    .bind(user.id)
    .fetch_optional(pool)
    .await?;

    if assigned.is_some() {
        Ok(())
    } else {
        // Return 404/403 consistently without leaking whether another event exists.
        Err(AppError::Forbidden(
            "Anda tidak memiliki akses ke event ini".to_string(),
        ))
    }
}

/// Verifies user can manage (create/edit/delete/import) inside the given event.
pub async fn require_event_admin(
    pool: &PgPool,
    user: &AuthenticatedUser,
    event_id: Uuid,
) -> Result<(), AppError> {
    if user.role == Role::Staff {
        return Err(AppError::Forbidden(
            "Aksi ini hanya untuk Admin Event atau Super Admin".to_string(),
        ));
    }
    require_event_access(pool, user, event_id).await
}

#[derive(Serialize, FromRow)]
pub struct RoomOption {
    pub id: Uuid,
    pub hotel_name: String,
    pub room_name: String,
    pub area_m2: Option<f64>,
    pub length_m: Option<f64>,
    pub width_m: Option<f64>,
    pub is_verified: bool,
}

/// Read-only room list for event creation. Creating/editing hotels & room sizes is super_admin only (Phase 3).
pub async fn list_room_options(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
) -> Result<Json<Vec<RoomOption>>, AppError> {
    let _user = require_full_auth(&auth_session, &session).await?;

    let rows: Vec<RoomOption> = sqlx::query_as(
        r#"
        SELECT r.id,
               h.name AS hotel_name,
               r.name AS room_name,
               r.area_m2::float8 AS area_m2,
               r.length_m::float8 AS length_m,
               r.width_m::float8 AS width_m,
               r.is_verified
        FROM rooms r
        JOIN hotels h ON h.id = r.hotel_id
        ORDER BY h.name ASC, r.name ASC
        "#,
    )
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(rows))
}

#[derive(Serialize, FromRow)]
pub struct EventItem {
    pub id: Uuid,
    pub event_code: String,
    pub name: String,
    pub description: Option<String>,
    pub room_id: Option<Uuid>,
    pub hotel_name: Option<String>,
    pub room_name: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub status: String,
    pub retention_delete_at: Option<DateTime<Utc>>,
    pub guest_count: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

async fn fetch_event_item(pool: &PgPool, event_id: Uuid) -> Result<EventItem, AppError> {
    sqlx::query_as(
        r#"
        SELECT e.id, e.event_code, e.name, e.description, e.room_id,
               h.name AS hotel_name, r.name AS room_name,
               e.starts_at, e.ends_at, e.status, e.retention_delete_at,
               (SELECT COUNT(*) FROM guests g WHERE g.event_id = e.id) AS guest_count,
               e.created_at, e.updated_at
        FROM events e
        LEFT JOIN rooms r ON r.id = e.room_id
        LEFT JOIN hotels h ON h.id = r.hotel_id
        WHERE e.id = $1
        "#,
    )
    .bind(event_id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| AppError::NotFound("Event tidak ditemukan".to_string()))
}

pub async fn list_events(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
) -> Result<Json<Vec<EventItem>>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;

    let rows: Vec<EventItem> = if user.role == Role::SuperAdmin {
        sqlx::query_as(
            r#"
            SELECT e.id, e.event_code, e.name, e.description, e.room_id,
                   h.name AS hotel_name, r.name AS room_name,
                   e.starts_at, e.ends_at, e.status, e.retention_delete_at,
                   (SELECT COUNT(*) FROM guests g WHERE g.event_id = e.id) AS guest_count,
                   e.created_at, e.updated_at
            FROM events e
            LEFT JOIN rooms r ON r.id = e.room_id
            LEFT JOIN hotels h ON h.id = r.hotel_id
            ORDER BY e.created_at DESC
            LIMIT 200
            "#,
        )
        .fetch_all(&state.pool)
        .await?
    } else {
        sqlx::query_as(
            r#"
            SELECT e.id, e.event_code, e.name, e.description, e.room_id,
                   h.name AS hotel_name, r.name AS room_name,
                   e.starts_at, e.ends_at, e.status, e.retention_delete_at,
                   (SELECT COUNT(*) FROM guests g WHERE g.event_id = e.id) AS guest_count,
                   e.created_at, e.updated_at
            FROM events e
            JOIN event_users eu ON eu.event_id = e.id AND eu.user_id = $1
            LEFT JOIN rooms r ON r.id = e.room_id
            LEFT JOIN hotels h ON h.id = r.hotel_id
            ORDER BY e.created_at DESC
            LIMIT 200
            "#,
        )
        .bind(user.id)
        .fetch_all(&state.pool)
        .await?
    };

    Ok(Json(rows))
}

pub async fn get_event(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(event_id): Path<Uuid>,
) -> Result<Json<EventItem>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;
    Ok(Json(fetch_event_item(&state.pool, event_id).await?))
}

#[derive(Deserialize)]
pub struct LookupEventRequest {
    pub event_code: String,
}

/// Rate-limited event lookup by code. Opens only for staff/admin assigned to it (or super_admin).
pub async fn lookup_event_by_code(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<LookupEventRequest>,
) -> Result<Json<EventItem>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    state
        .rate_limiter
        .check(
            "event_code",
            ip,
            state.config.rate_limit_code_lookup_per_min,
            Duration::from_secs(60),
        )
        .await?;

    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    let code = validate_event_code(&payload.event_code)?;

    let event_id: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM events WHERE event_code = $1")
            .bind(&code)
            .fetch_optional(&state.pool)
            .await?;

    let Some(event_id) = event_id else {
        return Err(AppError::NotFound(
            "Event tidak ditemukan atau Anda belum ditugaskan".to_string(),
        ));
    };

    if user.role != Role::SuperAdmin {
        let assigned: Option<Uuid> = sqlx::query_scalar(
            "SELECT event_id FROM event_users WHERE event_id = $1 AND user_id = $2",
        )
        .bind(event_id)
        .bind(user.id)
        .fetch_optional(&state.pool)
        .await?;
        if assigned.is_none() {
            write_audit_log(
                &state.pool,
                Some(user.id),
                None,
                "event.lookup_denied",
                "event",
                Some(&code),
                Some(ip),
                json!({}),
            )
            .await;
            return Err(AppError::NotFound(
                "Event tidak ditemukan atau Anda belum ditugaskan".to_string(),
            ));
        }
    }

    Ok(Json(fetch_event_item(&state.pool, event_id).await?))
}

#[derive(Deserialize)]
pub struct CreateEventRequest {
    pub name: String,
    pub event_code: Option<String>,
    pub description: Option<String>,
    pub room_id: Option<Uuid>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub retention_delete_at: Option<DateTime<Utc>>,
}

pub async fn create_event(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<CreateEventRequest>,
) -> Result<(StatusCode, Json<EventItem>), AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;

    if user.role == Role::Staff {
        return Err(AppError::Forbidden(
            "Petugas check-in tidak dapat membuat event".to_string(),
        ));
    }

    let name = payload.name.trim().to_string();
    if name.is_empty() || name.chars().count() > 150 {
        return Err(AppError::BadRequest(
            "Nama event wajib diisi (maks 150 karakter)".to_string(),
        ));
    }

    let event_code = match payload.event_code.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => validate_event_code(raw)?,
        None => generate_event_code(),
    };

    let description = payload
        .description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(1000).collect::<String>());

    if let (Some(start), Some(end)) = (payload.starts_at, payload.ends_at) {
        if end < start {
            return Err(AppError::BadRequest(
                "Waktu selesai tidak boleh lebih awal dari waktu mulai".to_string(),
            ));
        }
    }

    let mut tx = state.pool.begin().await?;
    let event_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO events (event_code, name, description, room_id, starts_at, ends_at, retention_delete_at, created_by)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        RETURNING id
        "#,
    )
    .bind(&event_code)
    .bind(&name)
    .bind(&description)
    .bind(payload.room_id)
    .bind(payload.starts_at)
    .bind(payload.ends_at)
    .bind(payload.retention_delete_at)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;

    // Creator is automatically assigned to the event.
    sqlx::query(
        "INSERT INTO event_users (event_id, user_id, assigned_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(event_id)
    .bind(user.id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "event.create",
        "event",
        Some(&event_id.to_string()),
        Some(ip),
        json!({ "event_code": event_code }),
    )
    .await;

    Ok((StatusCode::CREATED, Json(fetch_event_item(&state.pool, event_id).await?)))
}

#[derive(Deserialize)]
pub struct UpdateEventRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub room_id: Option<Uuid>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    pub status: Option<String>,
    pub retention_delete_at: Option<DateTime<Utc>>,
}

pub async fn update_event(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<UpdateEventRequest>,
) -> Result<Json<EventItem>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    if let Some(ref st) = payload.status {
        if !matches!(st.as_str(), "draft" | "active" | "archived") {
            return Err(AppError::BadRequest("Status event tidak valid".to_string()));
        }
    }

    let current: EventItem = fetch_event_item(&state.pool, event_id).await?;
    let new_name = match payload.name {
        Some(ref n) => {
            let trimmed = n.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 150 {
                return Err(AppError::BadRequest("Nama event tidak valid".to_string()));
            }
            trimmed.to_string()
        }
        None => current.name,
    };
    let new_desc = match payload.description {
        Some(ref d) => {
            let trimmed = d.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.chars().take(1000).collect::<String>())
            }
        }
        None => current.description,
    };
    let new_room_id = payload.room_id.or(current.room_id);
    let new_starts = payload.starts_at.or(current.starts_at);
    let new_ends = payload.ends_at.or(current.ends_at);
    let new_status = payload.status.unwrap_or(current.status);
    let new_retention = payload.retention_delete_at.or(current.retention_delete_at);

    sqlx::query(
        r#"
        UPDATE events
        SET name = $1, description = $2, room_id = $3, starts_at = $4, ends_at = $5,
            status = $6, retention_delete_at = $7, updated_at = now()
        WHERE id = $8
        "#,
    )
    .bind(&new_name)
    .bind(&new_desc)
    .bind(new_room_id)
    .bind(new_starts)
    .bind(new_ends)
    .bind(&new_status)
    .bind(new_retention)
    .bind(event_id)
    .execute(&state.pool)
    .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "event.update",
        "event",
        Some(&event_id.to_string()),
        Some(ip),
        json!({ "status": new_status }),
    )
    .await;

    Ok(Json(fetch_event_item(&state.pool, event_id).await?))
}

pub async fn duplicate_event(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
) -> Result<(StatusCode, Json<EventItem>), AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let mut tx = state.pool.begin().await?;
    let src: Option<(String, Option<String>, Option<Uuid>, Value)> = sqlx::query_as(
        "SELECT name, description, room_id, stage_json FROM events WHERE id = $1",
    )
    .bind(event_id)
    .fetch_optional(&mut *tx)
    .await?;

    let Some((src_name, src_desc, src_room, src_stage)) = src else {
        return Err(AppError::NotFound("Event sumber tidak ditemukan".to_string()));
    };

    let new_code = generate_event_code();
    let new_name = format!("{} (Salinan)", src_name);
    let new_id: Uuid = sqlx::query_scalar(
        r#"
        INSERT INTO events (event_code, name, description, room_id, stage_json, status, duplicated_from_id, created_by)
        VALUES ($1, $2, $3, $4, $5, 'draft', $6, $7)
        RETURNING id
        "#,
    )
    .bind(&new_code)
    .bind(&new_name)
    .bind(&src_desc)
    .bind(src_room)
    .bind(&src_stage)
    .bind(event_id)
    .bind(user.id)
    .fetch_one(&mut *tx)
    .await?;

    sqlx::query(
        "INSERT INTO event_users (event_id, user_id, assigned_by) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(new_id)
    .bind(user.id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(new_id),
        "event.duplicate",
        "event",
        Some(&new_id.to_string()),
        Some(ip),
        json!({ "source_event_id": event_id, "event_code": new_code }),
    )
    .await;

    Ok((StatusCode::CREATED, Json(fetch_event_item(&state.pool, new_id).await?)))
}

pub async fn archive_event(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
) -> Result<Json<EventItem>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    sqlx::query("UPDATE events SET status = 'archived', updated_at = now() WHERE id = $1")
        .bind(event_id)
        .execute(&state.pool)
        .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "event.archive",
        "event",
        Some(&event_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(fetch_event_item(&state.pool, event_id).await?))
}
