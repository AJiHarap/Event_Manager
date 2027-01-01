use axum::extract::{Path, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::FromRow;
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::csrf::verify_csrf_header;
use crate::error::AppError;
use crate::middleware::extract_client_ip;
use crate::routes::audit::write_audit_log;
use crate::routes::auth::{require_full_auth, AuthSession};
use crate::routes::events::{require_event_access, require_event_admin};
use crate::AppState;

#[derive(Serialize, FromRow)]
pub struct CheckInItem {
    pub id: Uuid,
    pub guest_id: Uuid,
    pub full_name: String,
    pub institution: Option<String>,
    pub category: String,
    pub invitation_code: String,
    pub seat_label: Option<String>,
    pub method: String,
    pub checked_in_at: DateTime<Utc>,
    pub checked_in_by_name: Option<String>,
}

#[derive(Serialize, FromRow)]
pub struct CategoryCount {
    pub category: String,
    pub total: i64,
    pub checked_in: i64,
}

#[derive(Serialize)]
pub struct CheckInOverview {
    pub event_id: Uuid,
    pub total_guests: i64,
    pub checked_in_count: i64,
    pub by_category: Vec<CategoryCount>,
    pub recent: Vec<CheckInItem>,
}

pub async fn get_checkins(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(event_id): Path<Uuid>,
) -> Result<Json<CheckInOverview>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;

    let by_category: Vec<CategoryCount> = sqlx::query_as(
        r#"
        SELECT g.category,
               COUNT(*)::bigint AS total,
               COUNT(c.id)::bigint AS checked_in
        FROM guests g
        LEFT JOIN check_ins c ON c.guest_id = g.id AND c.event_id = g.event_id
        WHERE g.event_id = $1
        GROUP BY g.category
        ORDER BY g.category ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    let total_guests: i64 = by_category.iter().map(|c| c.total).sum();
    let checked_in_count: i64 = by_category.iter().map(|c| c.checked_in).sum();

    let recent: Vec<CheckInItem> = sqlx::query_as(
        r#"
        SELECT c.id, c.guest_id, g.full_name, g.institution, g.category,
               g.invitation_code, s.label AS seat_label, c.method, c.checked_in_at,
               u.full_name AS checked_in_by_name
        FROM check_ins c
        JOIN guests g ON g.id = c.guest_id AND g.event_id = c.event_id
        LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
        LEFT JOIN users u ON u.id = c.checked_in_by
        WHERE c.event_id = $1
        ORDER BY c.checked_in_at DESC
        LIMIT 50
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(CheckInOverview {
        event_id,
        total_guests,
        checked_in_count,
        by_category,
        recent,
    }))
}

#[derive(Deserialize)]
pub struct CheckInRequest {
    pub qr_token: Option<String>,
    pub invitation_code: Option<String>,
    pub guest_id: Option<Uuid>,
    pub method: Option<String>,
    pub client_tx_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct CheckInResult {
    pub status: &'static str,
    pub message: String,
    pub guest: CheckInItem,
}

#[derive(FromRow)]
struct LookupGuestRow {
    id: Uuid,
    full_name: String,
    institution: Option<String>,
    category: String,
    invitation_code: String,
    seat_label: Option<String>,
}

pub async fn perform_checkin(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<CheckInRequest>,
) -> Result<Json<CheckInResult>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let method = match payload.method.as_deref() {
        Some("qr_camera") => "qr_camera",
        Some("qr_usb") => "qr_usb",
        _ => "manual",
    };

    let guest_opt: Option<LookupGuestRow> = if let Some(gid) = payload.guest_id {
        sqlx::query_as(
            r#"
            SELECT g.id, g.full_name, g.institution, g.category, g.invitation_code, s.label AS seat_label
            FROM guests g
            LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
            WHERE g.event_id = $1 AND g.id = $2
            "#,
        )
        .bind(event_id)
        .bind(gid)
        .fetch_optional(&state.pool)
        .await?
    } else if let Some(tok) = payload.qr_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        // Accept either opaque qr_token or invitation_code pasted/scanned via USB scanner
        sqlx::query_as(
            r#"
            SELECT g.id, g.full_name, g.institution, g.category, g.invitation_code, s.label AS seat_label
            FROM guests g
            LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
            WHERE g.event_id = $1 AND (g.qr_token = $2 OR upper(g.invitation_code) = upper($2))
            "#,
        )
        .bind(event_id)
        .bind(tok)
        .fetch_optional(&state.pool)
        .await?
    } else if let Some(code) = payload
        .invitation_code
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        sqlx::query_as(
            r#"
            SELECT g.id, g.full_name, g.institution, g.category, g.invitation_code, s.label AS seat_label
            FROM guests g
            LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
            WHERE g.event_id = $1 AND upper(g.invitation_code) = upper($2)
            "#,
        )
        .bind(event_id)
        .bind(code)
        .fetch_optional(&state.pool)
        .await?
    } else {
        return Err(AppError::BadRequest(
            "Berikan QR token, kode undangan, atau pilih tamu".to_string(),
        ));
    };

    let guest = guest_opt.ok_or_else(|| {
        AppError::NotFound("Tamu tidak ditemukan pada event ini. Periksa kembali QR atau kode undangan.".to_string())
    })?;

    // Check if already checked in
    let existing: Option<(Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, method, checked_in_at FROM check_ins WHERE event_id = $1 AND guest_id = $2",
    )
    .bind(event_id)
    .bind(guest.id)
    .fetch_optional(&state.pool)
    .await?;

    if let Some((cid, prev_method, checked_at)) = existing {
        return Ok(Json(CheckInResult {
            status: "already_checked_in",
            message: format!("{} sudah check-in sebelumnya.", guest.full_name),
            guest: CheckInItem {
                id: cid,
                guest_id: guest.id,
                full_name: guest.full_name,
                institution: guest.institution,
                category: guest.category,
                invitation_code: guest.invitation_code,
                seat_label: guest.seat_label,
                method: prev_method,
                checked_in_at: checked_at,
                checked_in_by_name: None,
            },
        }));
    }

    let inserted: (Uuid, DateTime<Utc>) = sqlx::query_as(
        r#"
        INSERT INTO check_ins (event_id, guest_id, checked_in_by, client_tx_id, method)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING id, checked_in_at
        "#,
    )
    .bind(event_id)
    .bind(guest.id)
    .bind(user.id)
    .bind(payload.client_tx_id)
    .bind(method)
    .fetch_one(&state.pool)
    .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "guest.checked_in",
        "check_in",
        Some(&inserted.0.to_string()),
        Some(ip),
        json!({ "guest_id": guest.id, "method": method }),
    )
    .await;

    Ok(Json(CheckInResult {
        status: "checked_in",
        message: format!("Selamat datang, {}!", guest.full_name),
        guest: CheckInItem {
            id: inserted.0,
            guest_id: guest.id,
            full_name: guest.full_name,
            institution: guest.institution,
            category: guest.category,
            invitation_code: guest.invitation_code,
            seat_label: guest.seat_label,
            method: method.to_string(),
            checked_in_at: inserted.1,
            checked_in_by_name: Some(user.full_name),
        },
    }))
}

pub async fn undo_checkin(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path((event_id, guest_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let res = sqlx::query("DELETE FROM check_ins WHERE event_id = $1 AND guest_id = $2")
        .bind(event_id)
        .bind(guest_id)
        .execute(&state.pool)
        .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Data check-in tidak ditemukan".to_string()));
    }

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "guest.checkin_reverted",
        "guest",
        Some(&guest_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}
