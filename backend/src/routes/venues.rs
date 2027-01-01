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
use crate::routes::auth::{require_full_auth, require_super_admin, AuthSession};
use crate::AppState;

#[derive(Serialize, FromRow)]
pub struct RoomDetail {
    pub id: Uuid,
    pub hotel_id: Uuid,
    pub name: String,
    pub area_m2: Option<f64>,
    pub length_m: Option<f64>,
    pub width_m: Option<f64>,
    pub is_verified: bool,
    pub doors_json: Value,
    pub pillars_json: Value,
    pub notes: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Serialize)]
pub struct HotelWithRooms {
    pub id: Uuid,
    pub name: String,
    pub address: Option<String>,
    pub city: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub rooms: Vec<RoomDetail>,
}

#[derive(FromRow)]
struct HotelRow {
    id: Uuid,
    name: String,
    address: Option<String>,
    city: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

pub async fn list_hotels(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
) -> Result<Json<Vec<HotelWithRooms>>, AppError> {
    let _user = require_full_auth(&auth_session, &session).await?;

    let hotels: Vec<HotelRow> = sqlx::query_as(
        "SELECT id, name, address, city, created_at, updated_at FROM hotels ORDER BY name ASC",
    )
    .fetch_all(&state.pool)
    .await?;

    let rooms: Vec<RoomDetail> = sqlx::query_as(
        r#"
        SELECT id, hotel_id, name,
               area_m2::float8 AS area_m2,
               length_m::float8 AS length_m,
               width_m::float8 AS width_m,
               is_verified, doors_json, pillars_json, notes, created_at, updated_at
        FROM rooms
        ORDER BY name ASC
        "#,
    )
    .fetch_all(&state.pool)
    .await?;

    let out = hotels
        .into_iter()
        .map(|h| {
            let hotel_rooms = rooms
                .iter()
                .filter(|r| r.hotel_id == h.id)
                .map(|r| RoomDetail {
                    id: r.id,
                    hotel_id: r.hotel_id,
                    name: r.name.clone(),
                    area_m2: r.area_m2,
                    length_m: r.length_m,
                    width_m: r.width_m,
                    is_verified: r.is_verified,
                    doors_json: r.doors_json.clone(),
                    pillars_json: r.pillars_json.clone(),
                    notes: r.notes.clone(),
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                })
                .collect();
            HotelWithRooms {
                id: h.id,
                name: h.name,
                address: h.address,
                city: h.city,
                created_at: h.created_at,
                updated_at: h.updated_at,
                rooms: hotel_rooms,
            }
        })
        .collect();

    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct CreateHotelRequest {
    pub name: String,
    pub address: Option<String>,
    pub city: Option<String>,
}

pub async fn create_hotel(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Json(payload): Json<CreateHotelRequest>,
) -> Result<(StatusCode, Json<HotelWithRooms>), AppError> {
    verify_csrf_header(&session, &headers).await?;
    let admin = require_super_admin(&auth_session, &session).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let name = payload.name.trim();
    if name.is_empty() || name.len() > 140 {
        return Err(AppError::BadRequest(
            "Nama hotel/venue wajib diisi (maks 140 karakter)".to_string(),
        ));
    }
    let city = payload
        .city
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Bengkulu");
    let address = payload
        .address
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let row: HotelRow = sqlx::query_as(
        r#"
        INSERT INTO hotels (name, address, city)
        VALUES ($1, $2, $3)
        RETURNING id, name, address, city, created_at, updated_at
        "#,
    )
    .bind(name)
    .bind(address)
    .bind(city)
    .fetch_one(&state.pool)
    .await
    .map_err(|err| {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return AppError::Conflict("Nama hotel/venue sudah terdaftar".to_string());
            }
        }
        AppError::internal(err)
    })?;

    write_audit_log(
        &state.pool,
        Some(admin.id),
        None,
        "hotel.created",
        "hotel",
        Some(&row.id.to_string()),
        Some(ip),
        json!({ "name": row.name }),
    )
    .await;

    Ok((
        StatusCode::CREATED,
        Json(HotelWithRooms {
            id: row.id,
            name: row.name,
            address: row.address,
            city: row.city,
            created_at: row.created_at,
            updated_at: row.updated_at,
            rooms: vec![],
        }),
    ))
}

#[derive(Deserialize)]
pub struct UpdateHotelRequest {
    pub name: Option<String>,
    pub address: Option<String>,
    pub city: Option<String>,
}

pub async fn update_hotel(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(hotel_id): Path<Uuid>,
    Json(payload): Json<UpdateHotelRequest>,
) -> Result<Json<HotelRowSerialize>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let admin = require_super_admin(&auth_session, &session).await?;
    let ip = extract_client_ip(&headers, &extensions);

    if let Some(ref name) = payload.name {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.len() > 140 {
            return Err(AppError::BadRequest("Nama hotel tidak valid".to_string()));
        }
    }

    let updated: Option<HotelRowSerialize> = sqlx::query_as(
        r#"
        UPDATE hotels
        SET name = COALESCE(NULLIF(TRIM($2), ''), name),
            address = CASE WHEN $3::text IS NULL THEN address ELSE NULLIF(TRIM($3), '') END,
            city = COALESCE(NULLIF(TRIM($4), ''), city),
            updated_at = now()
        WHERE id = $1
        RETURNING id, name, address, city, created_at, updated_at
        "#,
    )
    .bind(hotel_id)
    .bind(payload.name)
    .bind(payload.address)
    .bind(payload.city)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return AppError::Conflict("Nama hotel sudah digunakan".to_string());
            }
        }
        AppError::internal(err)
    })?;

    let hotel = updated.ok_or_else(|| AppError::NotFound("Hotel tidak ditemukan".to_string()))?;

    write_audit_log(
        &state.pool,
        Some(admin.id),
        None,
        "hotel.updated",
        "hotel",
        Some(&hotel.id.to_string()),
        Some(ip),
        json!({ "name": hotel.name }),
    )
    .await;

    Ok(Json(hotel))
}

#[derive(Serialize, FromRow)]
pub struct HotelRowSerialize {
    pub id: Uuid,
    pub name: String,
    pub address: Option<String>,
    pub city: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

pub async fn delete_hotel(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(hotel_id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let admin = require_super_admin(&auth_session, &session).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let res = sqlx::query("DELETE FROM hotels WHERE id = $1")
        .bind(hotel_id)
        .execute(&state.pool)
        .await
        .map_err(|err| {
            if let sqlx::Error::Database(db_err) = &err {
                if db_err.code().as_deref() == Some("23503") {
                    return AppError::Conflict(
                        "Hotel masih memiliki ruangan yang terpakai. Hapus atau pindahkan ruangan terlebih dahulu."
                            .to_string(),
                    );
                }
            }
            AppError::internal(err)
        })?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Hotel tidak ditemukan".to_string()));
    }

    write_audit_log(
        &state.pool,
        Some(admin.id),
        None,
        "hotel.deleted",
        "hotel",
        Some(&hotel_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
pub struct CreateRoomRequest {
    pub name: String,
    pub length_m: Option<f64>,
    pub width_m: Option<f64>,
    pub area_m2: Option<f64>,
    pub is_verified: Option<bool>,
    pub notes: Option<String>,
}

fn validate_positive_opt(val: Option<f64>, field: &str) -> Result<Option<f64>, AppError> {
    match val {
        None => Ok(None),
        Some(v) if v.is_finite() && v > 0.0 && v <= 5000.0 => Ok(Some((v * 100.0).round() / 100.0)),
        Some(_) => Err(AppError::BadRequest(format!(
            "{field} harus berupa angka positif yang wajar"
        ))),
    }
}

pub async fn create_room(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(hotel_id): Path<Uuid>,
    Json(payload): Json<CreateRoomRequest>,
) -> Result<(StatusCode, Json<RoomDetail>), AppError> {
    verify_csrf_header(&session, &headers).await?;
    let admin = require_super_admin(&auth_session, &session).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let name = payload.name.trim();
    if name.is_empty() || name.len() > 140 {
        return Err(AppError::BadRequest(
            "Nama ruangan wajib diisi (maks 140 karakter)".to_string(),
        ));
    }

    let length_m = validate_positive_opt(payload.length_m, "Panjang ruangan")?;
    let width_m = validate_positive_opt(payload.width_m, "Lebar ruangan")?;
    let computed_area = match (payload.area_m2, length_m, width_m) {
        (Some(a), _, _) => validate_positive_opt(Some(a), "Luas ruangan")?,
        (None, Some(l), Some(w)) => Some(((l * w) * 100.0).round() / 100.0),
        _ => None,
    };
    let notes = payload
        .notes
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let room: RoomDetail = sqlx::query_as(
        r#"
        INSERT INTO rooms (hotel_id, name, area_m2, length_m, width_m, is_verified, notes)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        RETURNING id, hotel_id, name,
                  area_m2::float8 AS area_m2,
                  length_m::float8 AS length_m,
                  width_m::float8 AS width_m,
                  is_verified, doors_json, pillars_json, notes, created_at, updated_at
        "#,
    )
    .bind(hotel_id)
    .bind(name)
    .bind(computed_area)
    .bind(length_m)
    .bind(width_m)
    .bind(payload.is_verified.unwrap_or(false))
    .bind(notes)
    .fetch_one(&state.pool)
    .await
    .map_err(|err| {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return AppError::Conflict("Nama ruangan sudah ada di hotel ini".to_string());
            }
            if db_err.code().as_deref() == Some("23503") {
                return AppError::NotFound("Hotel tidak ditemukan".to_string());
            }
        }
        AppError::internal(err)
    })?;

    write_audit_log(
        &state.pool,
        Some(admin.id),
        None,
        "room.created",
        "room",
        Some(&room.id.to_string()),
        Some(ip),
        json!({ "hotel_id": hotel_id, "name": room.name, "is_verified": room.is_verified }),
    )
    .await;

    Ok((StatusCode::CREATED, Json(room)))
}

#[derive(Deserialize)]
pub struct UpdateRoomRequest {
    pub name: Option<String>,
    pub length_m: Option<f64>,
    pub width_m: Option<f64>,
    pub area_m2: Option<f64>,
    pub is_verified: Option<bool>,
    pub notes: Option<String>,
}

pub async fn update_room(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(room_id): Path<Uuid>,
    Json(payload): Json<UpdateRoomRequest>,
) -> Result<Json<RoomDetail>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let admin = require_super_admin(&auth_session, &session).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let length_m = validate_positive_opt(payload.length_m, "Panjang ruangan")?;
    let width_m = validate_positive_opt(payload.width_m, "Lebar ruangan")?;
    let area_m2 = match (payload.area_m2, length_m, width_m) {
        (Some(a), _, _) => validate_positive_opt(Some(a), "Luas ruangan")?,
        (None, Some(l), Some(w)) => Some(((l * w) * 100.0).round() / 100.0),
        _ => None,
    };

    let updated: Option<RoomDetail> = sqlx::query_as(
        r#"
        UPDATE rooms
        SET name = COALESCE(NULLIF(TRIM($2), ''), name),
            length_m = COALESCE($3, length_m),
            width_m = COALESCE($4, width_m),
            area_m2 = COALESCE($5, area_m2),
            is_verified = COALESCE($6, is_verified),
            notes = CASE WHEN $7::text IS NULL THEN notes ELSE NULLIF(TRIM($7), '') END,
            updated_at = now()
        WHERE id = $1
        RETURNING id, hotel_id, name,
                  area_m2::float8 AS area_m2,
                  length_m::float8 AS length_m,
                  width_m::float8 AS width_m,
                  is_verified, doors_json, pillars_json, notes, created_at, updated_at
        "#,
    )
    .bind(room_id)
    .bind(payload.name)
    .bind(length_m)
    .bind(width_m)
    .bind(area_m2)
    .bind(payload.is_verified)
    .bind(payload.notes)
    .fetch_optional(&state.pool)
    .await
    .map_err(|err| {
        if let sqlx::Error::Database(db_err) = &err {
            if db_err.code().as_deref() == Some("23505") {
                return AppError::Conflict("Nama ruangan sudah digunakan di hotel ini".to_string());
            }
        }
        AppError::internal(err)
    })?;

    let room = updated.ok_or_else(|| AppError::NotFound("Ruangan tidak ditemukan".to_string()))?;

    write_audit_log(
        &state.pool,
        Some(admin.id),
        None,
        "room.updated",
        "room",
        Some(&room.id.to_string()),
        Some(ip),
        json!({ "name": room.name, "is_verified": room.is_verified }),
    )
    .await;

    Ok(Json(room))
}

pub async fn delete_room(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(room_id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let admin = require_super_admin(&auth_session, &session).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let res = sqlx::query("DELETE FROM rooms WHERE id = $1")
        .bind(room_id)
        .execute(&state.pool)
        .await
        .map_err(|err| {
            if let sqlx::Error::Database(db_err) = &err {
                if db_err.code().as_deref() == Some("23503") {
                    return AppError::Conflict(
                        "Ruangan sedang digunakan oleh event. Lepaskan atau arsipkan event tersebut dulu."
                            .to_string(),
                    );
                }
            }
            AppError::internal(err)
        })?;

    if res.rows_affected() == 0 {
        return Err(AppError::NotFound("Ruangan tidak ditemukan".to_string()));
    }

    write_audit_log(
        &state.pool,
        Some(admin.id),
        None,
        "room.deleted",
        "room",
        Some(&room_id.to_string()),
        Some(ip),
        json!({}),
    )
    .await;

    Ok(StatusCode::NO_CONTENT)
}
