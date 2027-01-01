use axum::extract::{Path, State};
use axum::http::{Extensions, HeaderMap};
use axum::Json;
use chrono::{DateTime, Utc};
use qrcode::render::svg;
use qrcode::QrCode;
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

fn generate_qr_svg(data: &str) -> Result<String, AppError> {
    let code = QrCode::new(data.as_bytes())
        .map_err(|_| AppError::internal_msg("failed to encode qr code"))?;
    let rendered = code
        .render::<svg::Color>()
        .min_dimensions(180, 180)
        .dark_color(svg::Color("#0f3a60"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    Ok(rendered)
}

#[derive(Serialize, FromRow)]
pub struct InvitationDesign {
    pub event_id: Uuid,
    pub width_mm: f64,
    pub height_mm: f64,
    pub orientation: String,
    pub fields_json: Value,
    pub back_config_json: Value,
    pub updated_at: DateTime<Utc>,
}

fn default_fields_json() -> Value {
    json!({
        "title": "UNDANGAN RESMI",
        "subtitle": "Kantor Perwakilan Bank Indonesia",
        "greeting": "Kepada Yth. Bapak/Ibu/Saudara/i",
        "footer": "Harap menunjukkan QR Code ini saat registrasi kehadiran.",
        "accent_color": "#0f3a60",
        "secondary_color": "#0f766e",
        "show_institution": true,
        "show_category": true,
        "show_seat": true,
        "show_date": true,
        "show_venue": true
    })
}

pub async fn get_design(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(event_id): Path<Uuid>,
) -> Result<Json<InvitationDesign>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;

    let existing: Option<InvitationDesign> = sqlx::query_as(
        r#"
        SELECT event_id,
               width_mm::float8 AS width_mm,
               height_mm::float8 AS height_mm,
               orientation, fields_json, back_config_json, updated_at
        FROM invitation_designs
        WHERE event_id = $1
        "#,
    )
    .bind(event_id)
    .fetch_optional(&state.pool)
    .await?;

    Ok(Json(existing.unwrap_or(InvitationDesign {
        event_id,
        width_mm: 148.0,
        height_mm: 210.0,
        orientation: "portrait".to_string(),
        fields_json: default_fields_json(),
        back_config_json: json!({ "note": "Mohon hadir 30 menit sebelum acara dimulai." }),
        updated_at: Utc::now(),
    })))
}

#[derive(Deserialize)]
pub struct UpdateInvitationDesignRequest {
    pub width_mm: Option<f64>,
    pub height_mm: Option<f64>,
    pub orientation: Option<String>,
    pub fields_json: Value,
    pub back_config_json: Option<Value>,
}

pub async fn update_design(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    headers: HeaderMap,
    extensions: Extensions,
    Path(event_id): Path<Uuid>,
    Json(payload): Json<UpdateInvitationDesignRequest>,
) -> Result<Json<InvitationDesign>, AppError> {
    verify_csrf_header(&session, &headers).await?;
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_admin(&state.pool, &user, event_id).await?;
    let ip = extract_client_ip(&headers, &extensions);

    let width_mm = payload.width_mm.unwrap_or(148.0).clamp(60.0, 420.0);
    let height_mm = payload.height_mm.unwrap_or(210.0).clamp(60.0, 594.0);
    let orientation = match payload.orientation.as_deref() {
        Some("landscape") => "landscape",
        _ => "portrait",
    };

    let saved: InvitationDesign = sqlx::query_as(
        r#"
        INSERT INTO invitation_designs (event_id, width_mm, height_mm, orientation, fields_json, back_config_json, updated_by)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        ON CONFLICT (event_id) DO UPDATE
            SET width_mm = EXCLUDED.width_mm,
                height_mm = EXCLUDED.height_mm,
                orientation = EXCLUDED.orientation,
                fields_json = EXCLUDED.fields_json,
                back_config_json = EXCLUDED.back_config_json,
                updated_by = EXCLUDED.updated_by,
                updated_at = now()
        RETURNING event_id,
                  width_mm::float8 AS width_mm,
                  height_mm::float8 AS height_mm,
                  orientation, fields_json, back_config_json, updated_at
        "#,
    )
    .bind(event_id)
    .bind(width_mm)
    .bind(height_mm)
    .bind(orientation)
    .bind(&payload.fields_json)
    .bind(payload.back_config_json.unwrap_or_else(|| json!({})))
    .bind(user.id)
    .fetch_one(&state.pool)
    .await?;

    write_audit_log(
        &state.pool,
        Some(user.id),
        Some(event_id),
        "invitation.design_updated",
        "invitation_design",
        Some(&event_id.to_string()),
        Some(ip),
        json!({ "orientation": saved.orientation }),
    )
    .await;

    Ok(Json(saved))
}

#[derive(Serialize)]
pub struct PrintableGuestCard {
    pub guest_id: Uuid,
    pub full_name: String,
    pub institution: Option<String>,
    pub category: String,
    pub invitation_code: String,
    pub seat_label: Option<String>,
    pub qr_svg: String,
}

#[derive(Serialize)]
pub struct BatchInvitationsResponse {
    pub event_name: String,
    pub event_code: String,
    pub starts_at: Option<DateTime<Utc>>,
    pub venue_label: Option<String>,
    pub design: InvitationDesign,
    pub cards: Vec<PrintableGuestCard>,
}

#[derive(FromRow)]
struct CardGuestRow {
    id: Uuid,
    full_name: String,
    institution: Option<String>,
    category: String,
    invitation_code: String,
    qr_token: String,
    seat_label: Option<String>,
}

#[derive(FromRow)]
struct EventMetaRow {
    name: String,
    event_code: String,
    starts_at: Option<DateTime<Utc>>,
    hotel_name: Option<String>,
    room_name: Option<String>,
}

pub async fn get_batch_invitations(
    State(state): State<AppState>,
    auth_session: AuthSession,
    session: Session,
    Path(event_id): Path<Uuid>,
) -> Result<Json<BatchInvitationsResponse>, AppError> {
    let user = require_full_auth(&auth_session, &session).await?;
    require_event_access(&state.pool, &user, event_id).await?;

    let meta: EventMetaRow = sqlx::query_as(
        r#"
        SELECT e.name, e.event_code, e.starts_at,
               h.name AS hotel_name, r.name AS room_name
        FROM events e
        LEFT JOIN rooms r ON r.id = e.room_id
        LEFT JOIN hotels h ON h.id = r.hotel_id
        WHERE e.id = $1
        "#,
    )
    .bind(event_id)
    .fetch_one(&state.pool)
    .await?;

    let design: Option<InvitationDesign> = sqlx::query_as(
        r#"
        SELECT event_id,
               width_mm::float8 AS width_mm,
               height_mm::float8 AS height_mm,
               orientation, fields_json, back_config_json, updated_at
        FROM invitation_designs
        WHERE event_id = $1
        "#,
    )
    .bind(event_id)
    .fetch_optional(&state.pool)
    .await?;

    let rows: Vec<CardGuestRow> = sqlx::query_as(
        r#"
        SELECT g.id, g.full_name, g.institution, g.category, g.invitation_code, g.qr_token,
               s.label AS seat_label
        FROM guests g
        LEFT JOIN seats s ON s.id = g.seat_id AND s.event_id = g.event_id
        WHERE g.event_id = $1
        ORDER BY
            CASE g.category
                WHEN 'vvip' THEN 1
                WHEN 'vip' THEN 2
                WHEN 'media' THEN 3
                WHEN 'committee' THEN 4
                ELSE 5
            END,
            lower(g.full_name) ASC
        LIMIT 500
        "#,
    )
    .bind(event_id)
    .fetch_all(&state.pool)
    .await?;

    let mut cards = Vec::with_capacity(rows.len());
    for r in rows {
        let qr_svg = generate_qr_svg(&r.qr_token)?;
        cards.push(PrintableGuestCard {
            guest_id: r.id,
            full_name: r.full_name,
            institution: r.institution,
            category: r.category,
            invitation_code: r.invitation_code,
            seat_label: r.seat_label,
            qr_svg,
        });
    }

    let venue_label = match (meta.hotel_name, meta.room_name) {
        (Some(h), Some(r)) => Some(format!("{h} — {r}")),
        (Some(h), None) => Some(h),
        (None, Some(r)) => Some(r),
        _ => None,
    };

    Ok(Json(BatchInvitationsResponse {
        event_name: meta.name,
        event_code: meta.event_code,
        starts_at: meta.starts_at,
        venue_label,
        design: design.unwrap_or(InvitationDesign {
            event_id,
            width_mm: 148.0,
            height_mm: 210.0,
            orientation: "portrait".to_string(),
            fields_json: default_fields_json(),
            back_config_json: json!({ "note": "Mohon hadir 30 menit sebelum acara dimulai." }),
            updated_at: Utc::now(),
        }),
        cards,
    }))
}
