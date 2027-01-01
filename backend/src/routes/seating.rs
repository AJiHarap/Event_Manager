use axum::extract::{Path, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::Json;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
pub struct SeatInfo {
    pub id: Uuid,
    pub table_id: Uuid,
    pub seat_number: i32,
    pub label: String,
    pub guest_id: Option<Uuid>,
    pub guest_name: Option<String>,
    pub guest_category: Option<String>,
    pub guest_institution: Option<String>,
}

#[derive(Serialize)]
pub struct TableWithSeats {
    pub id: Uuid,
    pub event_id: Uuid,
    pub label: String,
    pub shape: String,
    pub is_vip: bool,
    pub x_m: f64,
    pub y_m: f64,
    pub width_m: f64,
    pub height_m: f64,
    pub rotation_deg: f64,
    pub seat_count: i32,
    pub seats: Vec<SeatInfo>,
}

#[derive(FromRow)]
struct TableRow {
    id: Uuid,
    event_id: Uuid,
    label: String,
    shape: String,
    is_vip: bool,
    x_m: f64,
    y_m: f64,
    width_m: f64,
    height_m: f64,
    rotation_deg: f64,
    seat_count: i32,
}

#[derive(Serialize, FromRow)]
pub struct UnassignedGuest {
    pub id: Uuid,
    pub full_name: String,
    pub institution: Option<String>,
    pub category: String,
    pub invitation_code: String,
}

#[derive(Serialize)]
pub struct SeatingOverview {
    pub event_id: Uuid,
    pub event_name: String,
    pub room_id: Option<Uuid>,
    pub room_name: Option<String>,
    pub hotel_name: Option<String>,
    pub room_length_m: f64,
    pub room_width_m: f64,
    pub stage_json: Value,
    pub tables: Vec<TableWithSeats>,
    pub unassigned_guests: Vec<UnassignedGuest>,
    pub total_seats: usize,
    pub occupied_seats: usize,
}

#[derive(FromRow)]
struct EventRoomMeta {
    event_name: String,
    room_id: Option<Uuid>,
    room_name: Option<String>,
    hotel_name: Option<String>,
    room_length_m: Option<f64>,
    room_width_m: Option<f64>,
    stage_json: Value,
}

pub async fn get_seating(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(event_id): Path<Uuid>,
) -> Result<Json<SeatingOverview>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;

    let meta: EventRoomMeta = sqlx::query_as(
        r#"
        SELECT e.name AS event_name,
               e.room_id,
               r.name AS room_name,
               h.name AS hotel_name,
               r.length_m::float8 AS room_length_m,
               r.width_m::float8 AS room_width_m,
               e.stage_json
        FROM events e
        LEFT JOIN rooms r ON r.id = e.room_id
        LEFT JOIN hotels h ON h.id = r.hotel_id
        WHERE e.id = $1
        "#,
    )
    .bind(event_id)
    .fetch_one(&state.pool)
    .await?;

    let table_rows: Vec<TableRow> = sqlx::query_as(
        r#"
        SELECT id, event_id, label, shape, is_vip,
               x_m::float8 AS x_m,
               y_m::float8 AS y_m,
               width_m::float8 AS width_m,
               height_m::float8 AS height_m,
               rotation_deg::float8 AS rotation_deg,
               seat_count
        FROM tables
        WHERE event_id = $1
        ORDER BY is_vip DESC, label ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    let seat_rows: Vec<SeatInfo> = sqlx::query_as(
        r#"
        SELECT s.id, s.table_id, s.seat_number, s.label,
               g.id AS guest_id, g.full_name AS guest_name,
               g.category AS guest_category, g.institution AS guest_institution
        FROM seats s
        LEFT JOIN guests g ON g.seat_id = s.id AND g.event_id = s.event_id
        WHERE s.event_id = $1
        ORDER BY s.seat_number ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    let total_seats = seat_rows.len();
    let occupied_seats = seat_rows.iter().filter(|s| s.guest_id.is_some()).count();

    let tables = table_rows
        .into_iter()
        .map(|t| {
            let seats = seat_rows
                .iter()
                .filter(|s| s.table_id == t.id)
                .map(|s| SeatInfo {
                    id: s.id,
                    table_id: s.table_id,
                    seat_number: s.seat_number,
                    label: s.label.clone(),
                    guest_id: s.guest_id,
                    guest_name: s.guest_name.clone(),
                    guest_category: s.guest_category.clone(),
                    guest_institution: s.guest_institution.clone(),
                })
                .collect();
            TableWithSeats {
                id: t.id,
                event_id: t.event_id,
                label: t.label,
                shape: t.shape,
                is_vip: t.is_vip,
                x_m: t.x_m,
                y_m: t.y_m,
                width_m: t.width_m,
                height_m: t.height_m,
                rotation_deg: t.rotation_deg,
                seat_count: t.seat_count,
                seats,
            }
        })
        .collect();

    let unassigned_guests: Vec<UnassignedGuest> = sqlx::query_as(
        r#"
        SELECT id, full_name, institution, category, invitation_code
        FROM guests
        WHERE event_id = $1 AND seat_id IS NULL
        ORDER BY
            CASE category
                WHEN 'vvip' THEN 1
                WHEN 'vip' THEN 2
                WHEN 'media' THEN 3
                WHEN 'committee' THEN 4
                ELSE 5
            END,
            lower(full_name) ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    Ok(Json(SeatingOverview {
        event_id,
        event_name: meta.event_name,
        room_id: meta.room_id,
        room_name: meta.room_name,
        hotel_name: meta.hotel_name,
        room_length_m: meta.room_length_m.unwrap_or(24.0),
        room_width_m: meta.room_width_m.unwrap_or(16.0),
        stage_json: meta.stage_json,
        tables,
        unassigned_guests,
        total_seats,
        occupied_seats,
    }))
}

#[derive(Deserialize)]
pub struct UpdateStageRequest {
    pub stage_json: Value,
}

pub async fn update_stage(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<UpdateStageRequest>,
) -> Result<Json<Value>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    sqlx::query("UPDATE events SET stage_json = $2, updated_at = now() WHERE id = $1")
        .bind(event_id)
        .bind(&payload.stage_json)
        .execute(&state.pool)
        .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "seating.stage_updated",
        "event",
        Some(&event_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(Json(payload.stage_json))
}

fn validate_shape(raw: &str) -> Result<&'static str, AppError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "round" => Ok("round"),
        "rect" => Ok("rect"),
        "u_shape" => Ok("u_shape"),
        "row" => Ok("row"),
        _ => Err(AppError::BadRequest("Bentuk meja tidak valid".to_string())),
    }
}

#[derive(Deserialize)]
pub struct CreateTableRequest {
    pub label: String,
    pub shape: String,
    pub is_vip: Option<bool>,
    pub x_m: Option<f64>,
    pub y_m: Option<f64>,
    pub width_m: Option<f64>,
    pub height_m: Option<f64>,
    pub rotation_deg: Option<f64>,
    pub seat_count: i32,
}

pub async fn create_table(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<CreateTableRequest>,
) -> Result<(StatusCode, Json<TableWithSeats>), AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let label = payload.label.trim();
    if label.is_empty() || label.len() > 32 {
        return Err(AppError::BadRequest(
            "Label meja wajib diisi (maks 32 karakter)".to_string(),
        ));
    }
    let shape = validate_shape(&payload.shape)?;
    if !(1..=200).contains(&payload.seat_count) {
        return Err(AppError::BadRequest(
            "Jumlah kursi per meja harus 1–200".to_string(),
        ));
    }

    let x_m = payload.x_m.unwrap_or(2.0).clamp(0.0, 500.0);
    let y_m = payload.y_m.unwrap_or(4.0).clamp(0.0, 500.0);
    let width_m = payload
        .width_m
        .unwrap_or(if shape == "round" { 1.8 } else { 2.4 })
        .clamp(0.5, 50.0);
    let height_m = payload
        .height_m
        .unwrap_or(if shape == "round" { 1.8 } else { 1.1 })
        .clamp(0.5, 50.0);
    let rotation_deg = payload.rotation_deg.unwrap_or(0.0).rem_euclid(360.0);
    let is_vip = payload.is_vip.unwrap_or(false);

    let mut tx = state.pool.begin().await?;

    let row: TableRow = sqlx::query_as(
        r#"
        INSERT INTO tables (event_id, label, shape, is_vip, x_m, y_m, width_m, height_m, rotation_deg, seat_count)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
        RETURNING id, event_id, label, shape, is_vip,
                  x_m::float8 AS x_m, y_m::float8 AS y_m,
                  width_m::float8 AS width_m, height_m::float8 AS height_m,
                  rotation_deg::float8 AS rotation_deg, seat_count
        "#,
    )
    .bind(event_id)
    .bind(label)
    .bind(shape)
    .bind(is_vip)
    .bind(x_m)
    .bind(y_m)
    .bind(width_m)
    .bind(height_m)
    .bind(rotation_deg)
    .bind(payload.seat_count)
    .fetch_one(&mut *tx)
    .await
    .map_err(|err| {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return AppError::Conflict("Label meja sudah digunakan pada event ini".to_string());
            }
        }
        AppError::internal(err)
    })?;

    let mut seats = Vec::with_capacity(payload.seat_count as usize);
    for num in 1..=payload.seat_count {
        let seat_label = format!("{}-{num}", row.label);
        let seat_id: Uuid = sqlx::query_scalar(
            r#"
            INSERT INTO seats (event_id, table_id, seat_number, label)
            VALUES ($1, $2, $3, $4)
            RETURNING id
            "#,
        )
        .bind(event_id)
        .bind(row.id)
        .bind(num)
        .bind(&seat_label)
        .fetch_one(&mut *tx)
        .await?;

        seats.push(SeatInfo {
            id: seat_id,
            table_id: row.id,
            seat_number: num,
            label: seat_label,
            guest_id: None,
            guest_name: None,
            guest_category: None,
            guest_institution: None,
        });
    }

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "table.created",
        "table",
        Some(&row.id.to_string()),
        Some(ip),
        json!({ "label": row.label, "seat_count": row.seat_count, "is_vip": row.is_vip }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(TableWithSeats {
            id: row.id,
            event_id: row.event_id,
            label: row.label,
            shape: row.shape,
            is_vip: row.is_vip,
            x_m: row.x_m,
            y_m: row.y_m,
            width_m: row.width_m,
            height_m: row.height_m,
            rotation_deg: row.rotation_deg,
            seat_count: row.seat_count,
            seats,
        }),
    ))
}

#[derive(Deserialize)]
pub struct UpdateTableRequest {
    pub label: Option<String>,
    pub shape: Option<String>,
    pub is_vip: Option<bool>,
    pub x_m: Option<f64>,
    pub y_m: Option<f64>,
    pub width_m: Option<f64>,
    pub height_m: Option<f64>,
    pub rotation_deg: Option<f64>,
    pub seat_count: Option<i32>,
}

pub async fn update_table(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    _extensions: Extensions,
    Path((event_id, table_id)): Path<(Uuid, Uuid)>,
    Json(payload): Json<UpdateTableRequest>,
) -> Result<Json<TableWithSeats>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;

    let shape = match payload.shape.as_deref() {
        Some(s) => Some(validate_shape(s)?),
        None => None,
    };
    if let Some(sc) = payload.seat_count {
        if !(1..=200).contains(&sc) {
            return Err(AppError::BadRequest(
                "Jumlah kursi per meja harus 1–200".to_string(),
            ));
        }
    }

    let mut tx = state.pool.begin().await?;

    let updated: Option<TableRow> = sqlx::query_as(
        r#"
        UPDATE tables
        SET label = COALESCE(NULLIF(TRIM($3), ''), label),
            shape = COALESCE($4, shape),
            is_vip = COALESCE($5, is_vip),
            x_m = COALESCE($6, x_m),
            y_m = COALESCE($7, y_m),
            width_m = COALESCE($8, width_m),
            height_m = COALESCE($9, height_m),
            rotation_deg = COALESCE($10, rotation_deg),
            seat_count = COALESCE($11, seat_count),
            updated_at = now()
        WHERE event_id = $1 AND id = $2
        RETURNING id, event_id, label, shape, is_vip,
                  x_m::float8 AS x_m, y_m::float8 AS y_m,
                  width_m::float8 AS width_m, height_m::float8 AS height_m,
                  rotation_deg::float8 AS rotation_deg, seat_count
        "#,
    )
    .bind(event_id)
    .bind(table_id)
    .bind(payload.label)
    .bind(shape)
    .bind(payload.is_vip)
    .bind(payload.x_m.map(|v| v.clamp(0.0, 500.0)))
    .bind(payload.y_m.map(|v| v.clamp(0.0, 500.0)))
    .bind(payload.width_m.map(|v| v.clamp(0.5, 50.0)))
    .bind(payload.height_m.map(|v| v.clamp(0.5, 50.0)))
    .bind(payload.rotation_deg.map(|v| v.rem_euclid(360.0)))
    .bind(payload.seat_count)
    .fetch_optional(&mut *tx)
    .await
    .map_err(|err| {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return AppError::Conflict("Label meja sudah digunakan pada event ini".to_string());
            }
        }
        AppError::internal(err)
    })?;

    let row = updated.ok_or_else(|| AppError::NotFound("Meja tidak ditemukan".to_string()))?;

    // Sync seat labels if renamed
    sqlx::query("UPDATE seats SET label = $3 || '-' || seat_number::text WHERE event_id = $1 AND table_id = $2")
        .bind(event_id)
        .bind(table_id)
        .bind(&row.label)
        .execute(&mut *tx)
        .await?;

    // Sync seat count (add missing, remove surplus)
    let existing_max: i32 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(seat_number), 0) FROM seats WHERE event_id = $1 AND table_id = $2",
    )
    .bind(event_id)
    .bind(table_id)
    .fetch_one(&mut *tx)
    .await?;

    if row.seat_count > existing_max {
        for num in (existing_max + 1)..=row.seat_count {
            let seat_label = format!("{}-{num}", row.label);
            sqlx::query(
                "INSERT INTO seats (event_id, table_id, seat_number, label) VALUES ($1, $2, $3, $4)",
            )
            .bind(event_id)
            .bind(table_id)
            .bind(num)
            .bind(&seat_label)
            .execute(&mut *tx)
            .await?;
        }
    } else if row.seat_count < existing_max {
        sqlx::query(
            "DELETE FROM seats WHERE event_id = $1 AND table_id = $2 AND seat_number > $3",
        )
        .bind(event_id)
        .bind(table_id)
        .bind(row.seat_count)
        .execute(&mut *tx)
        .await?;
    }

    let seats: Vec<SeatInfo> = sqlx::query_as(
        r#"
        SELECT s.id, s.table_id, s.seat_number, s.label,
               g.id AS guest_id, g.full_name AS guest_name,
               g.category AS guest_category, g.institution AS guest_institution
        FROM seats s
        LEFT JOIN guests g ON g.seat_id = s.id AND g.event_id = s.event_id
        WHERE s.event_id = $1 AND s.table_id = $2
        ORDER BY s.seat_number ASC
        "#,
    )
    .bind(event_id)
    .bind(table_id)
    .fetch_all(&mut *tx)
    .await?;

    tx.commit().await?;

    Ok(Json(TableWithSeats {
        id: row.id,
        event_id: row.event_id,
        label: row.label,
        shape: row.shape,
        is_vip: row.is_vip,
        x_m: row.x_m,
        y_m: row.y_m,
        width_m: row.width_m,
        height_m: row.height_m,
        rotation_deg: row.rotation_deg,
        seat_count: row.seat_count,
        seats,
    }))
}

pub async fn delete_table(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path((event_id, table_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let res = sqlx::query("DELETE FROM tables WHERE event_id = $1 AND id = $2")
        .bind(event_id)
        .bind(table_id)
        .execute(&state.pool)
        .await?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Meja tidak ditemukan".to_string()));
    }

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "table.deleted",
        "table",
        Some(&table_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct AssignSeatRequest {
    pub seat_id: Uuid,
    pub guest_id: Option<Uuid>,
}

#[derive(Serialize)]
pub struct StatusOk {
    pub ok: bool,
}

pub async fn assign_seat(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<AssignSeatRequest>,
) -> Result<Json<StatusOk>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let result: Option<(Option<Uuid>,)> = sqlx::query_as(
        r#"
        WITH target_seat AS (
            SELECT id FROM seats WHERE event_id = $1 AND id = $2
        ),
        cleared AS (
            UPDATE guests
            SET seat_id = NULL, updated_at = now()
            WHERE event_id = $1
              AND seat_id = (SELECT id FROM target_seat)
              AND ($3::uuid IS NULL OR id <> $3::uuid)
            RETURNING id
        ),
        assigned AS (
            UPDATE guests
            SET seat_id = (SELECT id FROM target_seat), updated_at = now()
            WHERE event_id = $1
              AND $3::uuid IS NOT NULL
              AND id = $3::uuid
              AND EXISTS (SELECT 1 FROM target_seat)
            RETURNING id
        )
        SELECT (SELECT id FROM target_seat) AS seat_id
        "#,
    )
    .bind(event_id)
    .bind(payload.seat_id)
    .bind(payload.guest_id)
    .fetch_optional(&state.pool)
    .await?;

    if result.and_then(|r| r.0).is_none() {
        return Err(AppError::NotFound("Kursi tidak ditemukan".to_string()));
    }

    let pool_clone = state.pool.clone();
    let actor_id = user.id;
    let seat_id_str = payload.seat_id.to_string();
    let guest_id_opt = payload.guest_id;
    tokio::spawn(async move {
        write_audit_log(
            &pool_clone,
            Some(actor_id),
            Some(event_id),
            "seat.assigned",
            "seat",
            Some(&seat_id_str),
            Some(ip),
            json!({ "guest_id": guest_id_opt }),
        )
        .await;
    });

    Ok(Json(StatusOk { ok: true }))
}

#[derive(Serialize)]
pub struct AutoAssignResponse {
    pub assigned_count: usize,
}

pub async fn auto_assign_seats(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
) -> Result<Json<AutoAssignResponse>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let mut tx = state.pool.begin().await?;

    let guests: Vec<(Uuid, String)> = sqlx::query_as(
        r#"
        SELECT id, category
        FROM guests
        WHERE event_id = $1 AND seat_id IS NULL
        ORDER BY
            CASE category
                WHEN 'vvip' THEN 1
                WHEN 'vip' THEN 2
                WHEN 'media' THEN 3
                WHEN 'committee' THEN 4
                ELSE 5
            END,
            lower(full_name) ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&mut *tx)
    .await?;

    let open_seats: Vec<(Uuid, bool)> = sqlx::query_as(
        r#"
        SELECT s.id, t.is_vip
        FROM seats s
        JOIN tables t ON t.id = s.table_id
        LEFT JOIN guests g ON g.seat_id = s.id AND g.event_id = s.event_id
        WHERE s.event_id = $1 AND g.id IS NULL
        ORDER BY t.is_vip DESC, t.label ASC, s.seat_number ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&mut *tx)
    .await?;

    let mut vip_pool: Vec<Uuid> = open_seats.iter().filter(|s| s.1).map(|s| s.0).collect();
    let mut reg_pool: Vec<Uuid> = open_seats.iter().filter(|s| !s.1).map(|s| s.0).collect();
    let mut assigned = 0usize;

    for (guest_id, category) in guests {
        let seat_opt = if matches!(category.as_str(), "vvip" | "vip") {
            if !vip_pool.is_empty() {
                Some(vip_pool.remove(0))
            } else if !reg_pool.is_empty() {
                Some(reg_pool.remove(0))
            } else {
                None
            }
        } else if !reg_pool.is_empty() {
            Some(reg_pool.remove(0))
        } else {
            // Do NOT place regular/media/committee guests into VIP tables during auto-assign.
            None
        };

        let Some(seat_id) = seat_opt else { continue };

        sqlx::query("UPDATE guests SET seat_id = $3, updated_at = now() WHERE event_id = $1 AND id = $2")
            .bind(event_id)
            .bind(guest_id)
            .bind(seat_id)
            .execute(&mut *tx)
            .await?;
        assigned += 1;
    }

    tx.commit().await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "seat.auto_assigned",
        "event",
        Some(&event_id.to_string()),
        Some(ip),
        json!({ "assigned_count": assigned }),
    )
    .await;

    Ok(Json(AutoAssignResponse {
        assigned_count: assigned,
    }))
}

#[derive(Serialize, FromRow)]
pub struct LayoutTemplateItem {
    pub id: Uuid,
    pub room_id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

pub async fn list_room_templates(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(room_id): Path<Uuid>,
) -> Result<Json<Vec<LayoutTemplateItem>>, AppError> {
    let _user = require_full_auth(&auth_session, &session).await?;
    let rows: Vec<LayoutTemplateItem> = sqlx::query_as(
        "SELECT id, room_id, name, created_at FROM layout_templates WHERE room_id = $1 ORDER BY created_at DESC",
    )
    .bind(room_id)
    .fetch_all(&state.pool)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
pub struct SaveTemplateRequest {
    pub name: String,
}

pub async fn save_layout_template(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<SaveTemplateRequest>,
) -> Result<(StatusCode, Json<LayoutTemplateItem>), AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let name = payload.name.trim();
    if name.is_empty() || name.len() > 100 {
        return Err(AppError::BadRequest(
            "Nama template wajib diisi (maks 100 karakter)".to_string(),
        ));
    }

    let (room_id, stage_json): (Option<Uuid>, Value) =
        sqlx::query_as("SELECT room_id, stage_json FROM events WHERE id = $1")
            .bind(event_id)
            .fetch_one(&state.pool)
            .await?;

    let room_id = room_id.ok_or_else(|| {
        AppError::BadRequest("Event belum memiliki ruangan untuk menyimpan template".to_string())
    })?;

    let tables: Vec<TableRow> = sqlx::query_as(
        r#"
        SELECT id, event_id, label, shape, is_vip,
               x_m::float8 AS x_m, y_m::float8 AS y_m,
               width_m::float8 AS width_m, height_m::float8 AS height_m,
               rotation_deg::float8 AS rotation_deg, seat_count
        FROM tables WHERE event_id = $1 ORDER BY label ASC
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    let tables_json = Value::Array(
        tables
            .into_iter()
            .map(|t| {
                json!({
                    "label": t.label,
                    "shape": t.shape,
                    "is_vip": t.is_vip,
                    "x_m": t.x_m,
                    "y_m": t.y_m,
                    "width_m": t.width_m,
                    "height_m": t.height_m,
                    "rotation_deg": t.rotation_deg,
                    "seat_count": t.seat_count,
                })
            })
            .collect(),
    );

    let tpl: LayoutTemplateItem = sqlx::query_as(
        r#"
        INSERT INTO layout_templates (room_id, name, stage_json, tables_json, created_by)
        VALUES ($1, $2, $3, $4, $5)
        ON CONFLICT (room_id, name) DO UPDATE
            SET stage_json = EXCLUDED.stage_json,
                tables_json = EXCLUDED.tables_json,
                updated_at = now()
        RETURNING id, room_id, name, created_at
        "#,
    )
    .bind(room_id)
    .bind(name)
    .bind(stage_json)
    .bind(tables_json)
    .bind(user.id)
    .fetch_one(&state.pool)
    .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "seating.template_saved",
        "layout_template",
        Some(&tpl.id.to_string()),
        Some(ip),
        json!({ "name": tpl.name, "room_id": room_id }),
    )
    .await;

    Ok((StatusCode::CREATED, Json(tpl)))
}
