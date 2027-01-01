use axum::extract::{Multipart, Path, Query, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{FromRow, QueryBuilder};
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::csrf::verify_csrf_header;
use crate::error::AppError;
use crate::middleware::extract_client_ip;
use crate::routes::audit::write_audit_log;
use crate::routes::auth::{require_full_auth, AuthSession};
use crate::routes::events::{require_event_access, require_event_admin};
use crate::services::guest_import::{
    generate_invitation_code, generate_qr_token, normalize_category, parse_guest_import,
    ImportRowError, MAX_IMPORT_BYTES,
};
use crate::AppState;

#[derive(Deserialize)]
pub struct ListGuestsQuery {
    pub search: Option<String>,
    pub category: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Serialize, FromRow)]
pub struct GuestItem {
    pub id: Uuid,
    pub event_id: Uuid,
    pub full_name: String,
    pub institution: Option<String>,
    pub category: String,
    pub phone: Option<String>,
    pub notes: Option<String>,
    pub invitation_code: String,
    pub seat_id: Option<Uuid>,
    pub seat_label: Option<String>,
    pub checked_in_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

pub async fn list_guests(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(event_id): Path<Uuid>,
    Query(query): Query<ListGuestsQuery>,
) -> Result<Json<Vec<GuestItem>>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;

    let limit = query.limit.unwrap_or(100).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);

    // Whitelisted ORDER BY columns & directions to prevent SQL injection.
    let sort_col = match query.sort.as_deref() {
        Some("full_name") => "g.full_name",
        Some("institution") => "g.institution",
        Some("category") => "g.category",
        Some("invitation_code") => "g.invitation_code",
        _ => "g.created_at",
    };
    let sort_dir = match query.dir.as_deref() {
        Some(d) if d.eq_ignore_ascii_case("asc") => "ASC",
        _ => "DESC",
    };

    let mut qb = QueryBuilder::new(
        r#"
        SELECT g.id, g.event_id, g.full_name, g.institution, g.category, g.phone, g.notes,
               g.invitation_code, g.seat_id, s.label AS seat_label, c.checked_in_at, g.created_at
        FROM guests g
        LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
        LEFT JOIN check_ins c ON c.guest_id = g.id AND c.event_id = g.event_id
        WHERE g.event_id =
        "#,
    );
    qb.push_bind(event_id);

    if let Some(search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if search.len() > 100 {
            return Err(AppError::BadRequest(
                "Kata kunci pencarian terlalu panjang".to_string(),
            ));
        }
        let pattern = format!("%{}%", search.to_ascii_lowercase());
        qb.push(" AND (lower(g.full_name) LIKE ")
            .push_bind(pattern.clone())
            .push(" OR lower(COALESCE(g.institution, '')) LIKE ")
            .push_bind(pattern.clone())
            .push(" OR lower(g.invitation_code) LIKE ")
            .push_bind(pattern)
            .push(")");
    }

    if let Some(cat_raw) = query.category.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let cat = normalize_category(cat_raw)?;
        qb.push(" AND g.category = ").push_bind(cat);
    }

    qb.push(" ORDER BY ")
        .push(sort_col)
        .push(" ")
        .push(sort_dir)
        .push(" LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<GuestItem> = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct CreateGuestRequest {
    pub full_name: String,
    pub institution: Option<String>,
    pub category: Option<String>,
    pub phone: Option<String>,
    pub notes: Option<String>,
}

pub async fn create_guest(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<CreateGuestRequest>,
) -> Result<(StatusCode, Json<GuestItem>), AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let full_name = payload.full_name.trim().to_string();
    if full_name.is_empty() || full_name.chars().count() > 150 {
        return Err(AppError::BadRequest(
            "Nama tamu wajib diisi (maks 150 karakter)".to_string(),
        ));
    }

    let category = normalize_category(payload.category.as_deref().unwrap_or("regular"))?;
    let institution = payload
        .institution
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(150).collect::<String>());
    let phone = payload
        .phone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(40).collect::<String>());
    let notes = payload
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(500).collect::<String>());

    let invitation_code = generate_invitation_code();
    let qr_token = generate_qr_token();

    let (id, created_at): (Uuid, DateTime<Utc>) = sqlx::query_as(
        r#"
        INSERT INTO guests (event_id, full_name, institution, category, phone, notes, invitation_code, qr_token)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        RETURNING id, created_at
        "#,
    )
    .bind(event_id)
    .bind(&full_name)
    .bind(&institution)
    .bind(&category)
    .bind(&phone)
    .bind(&notes)
    .bind(&invitation_code)
    .bind(&qr_token)
    .fetch_one(&state.pool)
    .await?;

    let pool_clone = state.pool.clone();
    let actor_id = user.id;
    let id_str = id.to_string();
    let cat_clone = category.clone();
    tokio::spawn(async move {
        write_audit_log(
            &pool_clone,
            Some(actor_id),
            Some(event_id),
            "guest.create",
            "guest",
            Some(&id_str),
            Some(ip),
            json!({ "category": cat_clone }),
        )
        .await;
    });

    Ok((
        StatusCode::CREATED,
        Json(GuestItem {
            id,
            event_id,
            full_name,
            institution,
            category,
            phone,
            notes,
            invitation_code,
            seat_id: None,
            seat_label: None,
            checked_in_at: None,
            created_at,
        }),
    ))
}

#[derive(Deserialize)]
pub struct UpdateGuestRequest {
    pub full_name: Option<String>,
    pub institution: Option<String>,
    pub category: Option<String>,
    pub phone: Option<String>,
    pub notes: Option<String>,
}

pub async fn update_guest(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path((event_id, guest_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<UpdateGuestRequest>,
) -> Result<Json<GuestItem>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let existing: Option<(String, Option<String>, String, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT full_name, institution, category, phone, notes FROM guests WHERE event_id = $1 AND id = $2",
        )
        .bind(event_id)
        .bind(guest_id)
        .fetch_optional(&state.pool)
        .await?;

    let Some(cur) = existing else {
        return Err(AppError::NotFound("Tamu tidak ditemukan di event ini".to_string()));
    };

    let full_name = match payload.full_name {
        Some(ref n) => {
            let trimmed = n.trim();
            if trimmed.is_empty() || trimmed.chars().count() > 150 {
                return Err(AppError::BadRequest("Nama tamu tidak valid".to_string()));
            }
            trimmed.to_string()
        }
        None => cur.0,
    };

    let category = match payload.category {
        Some(ref c) => normalize_category(c)?,
        None => cur.2,
    };

    let institution = match payload.institution {
        Some(ref v) => {
            let t = v.trim();
            if t.is_empty() { None } else { Some(t.chars().take(150).collect()) }
        }
        None => cur.1,
    };
    let phone = match payload.phone {
        Some(ref v) => {
            let t = v.trim();
            if t.is_empty() { None } else { Some(t.chars().take(40).collect()) }
        }
        None => cur.3,
    };
    let notes = match payload.notes {
        Some(ref v) => {
            let t = v.trim();
            if t.is_empty() { None } else { Some(t.chars().take(500).collect()) }
        }
        None => cur.4,
    };

    sqlx::query(
        r#"
        UPDATE guests
        SET full_name = $1, institution = $2, category = $3, phone = $4, notes = $5, updated_at = now()
        WHERE event_id = $6 AND id = $7
        "#,
    )
    .bind(&full_name)
    .bind(&institution)
    .bind(&category)
    .bind(&phone)
    .bind(&notes)
    .bind(event_id)
    .bind(guest_id)
    .execute(&state.pool)
    .await?;

    let updated: GuestItem = sqlx::query_as(
        r#"
        SELECT g.id, g.event_id, g.full_name, g.institution, g.category, g.phone, g.notes,
               g.invitation_code, g.seat_id, s.label AS seat_label, c.checked_in_at, g.created_at
        FROM guests g
        LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
        LEFT JOIN check_ins c ON c.guest_id = g.id AND c.event_id = g.event_id
        WHERE g.event_id = $1 AND g.id = $2
        "#,
    )
    .bind(event_id)
    .bind(guest_id)
    .fetch_one(&state.pool)
    .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "guest.update",
        "guest",
        Some(&guest_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(updated))
}

#[derive(Serialize)]
pub struct DeleteResponse {
    pub deleted: u64,
}

pub async fn delete_guest(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path((event_id, guest_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<DeleteResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let res = sqlx::query("DELETE FROM guests WHERE event_id = $1 AND id = $2")
        .bind(event_id)
        .bind(guest_id)
        .execute(&state.pool)
        .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Tamu tidak ditemukan di event ini".to_string()));
    }

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "guest.delete",
        "guest",
        Some(&guest_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(DeleteResponse {
        deleted: res.rows_affected(),
    }))
}

#[derive(Deserialize)]
pub struct ImportQuery {
    pub dry_run: Option<bool>,
}

#[derive(Serialize)]
pub struct ImportGuestResponse {
    pub dry_run: bool,
    pub total_valid: usize,
    pub inserted: usize,
    pub errors: Vec<ImportRowError>,
}

/// Imports ONLY people (guests) from .xlsx / .xls / .csv.
pub async fn import_guests(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Query(query): Query<ImportQuery>,
    mut multipart: Multipart,
) -> Result<Json<ImportGuestResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let mut file_name = String::new();
    let mut file_bytes: Vec<u8> = Vec::new();

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| AppError::BadRequest("Unggahan file tidak valid".to_string()))?
    {
        if field.name() == Some("file") {
            file_name = field.file_name().unwrap_or("").to_string();
            let data = field
                .bytes()
                .await
                .map_err(|_| AppError::BadRequest("Gagal membaca isi file unggahan".to_string()))?;
            if data.len() > MAX_IMPORT_BYTES {
                return Err(AppError::BadRequest(
                    "Ukuran file melebihi batas maksimum 5 MB".to_string(),
                ));
            }
            file_bytes = data.to_vec();
            break;
        }
    }

    if file_bytes.is_empty() {
        return Err(AppError::BadRequest("Field 'file' wajib diunggah".to_string()));
    }

    let parsed = parse_guest_import(&file_name, &file_bytes)?;
    let dry_run = query.dry_run.unwrap_or(false);

    if dry_run || parsed.valid_rows.is_empty() {
        return Ok(Json(ImportGuestResponse {
            dry_run: true,
            total_valid: parsed.valid_rows.len(),
            inserted: 0,
            errors: parsed.errors,
        }));
    }

    let mut tx = state.pool.begin().await?;
    let mut inserted = 0usize;

    for row in &parsed.valid_rows {
        let invitation_code = generate_invitation_code();
        let qr_token = generate_qr_token();
        sqlx::query(
            r#"
            INSERT INTO guests (event_id, full_name, institution, category, phone, notes, invitation_code, qr_token)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
        )
        .bind(event_id)
        .bind(&row.full_name)
        .bind(&row.institution)
        .bind(&row.category)
        .bind(&row.phone)
        .bind(&row.notes)
        .bind(&invitation_code)
        .bind(&qr_token)
        .execute(&mut *tx)
        .await?;
        inserted += 1;
    }

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "guest.import",
        "guest",
        None,
        Some(ip),
        json!({ "inserted": inserted, "error_count": parsed.errors.len() }),
    )
    .await;

    Ok(Json(ImportGuestResponse {
        dry_run: false,
        total_valid: parsed.valid_rows.len(),
        inserted,
        errors: parsed.errors,
    }))
}

/// Deletes guest PII once an event's retention_delete_at timestamp has passed.
pub async fn purge_expired_guests(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
) -> Result<Json<DeleteResponse>, AppError> {
    let ip = extract_client_ip(&headers, &extensions);
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let allowed: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM events WHERE id = $1 AND retention_delete_at IS NOT NULL AND retention_delete_at <= now()",
    )
    .bind(event_id)
    .fetch_optional(&state.pool)
    .await?;

    if allowed.is_none() {
        return Err(AppError::BadRequest(
            "Masa retensi event ini belum berakhir atau belum diatur".to_string(),
        ));
    }

    let res = sqlx::query("DELETE FROM guests WHERE event_id = $1")
        .bind(event_id)
        .execute(&state.pool)
        .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "guest.retention_purge",
        "event",
        Some(&event_id.to_string()),
        Some(ip),
        json!({ "deleted": res.rows_affected() }),
    )
    .await;

    Ok(Json(DeleteResponse {
        deleted: res.rows_affected(),
    }))
}
