use axum::extract::{Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use ipnetwork::IpNetwork;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{FromRow, PgPool, QueryBuilder};
use std::net::IpAddr;
use tower_sessions::Session;
use uuid::Uuid;

use crate::auth::backend::PgAuthBackend;
use crate::error::AppError;
use crate::routes::auth::require_super_admin;
use crate::AppState;

pub async fn write_audit_log(
    pool: &PgPool,
    actor_id: Option<Uuid>,
    event_id: Option<Uuid>,
    action: &str,
    entity_type: &str,
    entity_id: Option<&str>,
    ip_address: Option<IpAddr>,
    metadata: Value,
) {
    let ip_net = ip_address.map(IpNetwork::from);
    let result = sqlx::query(
        r#"
        INSERT INTO audit_logs (actor_id, event_id, action, entity_type, entity_id, ip_address, metadata)
        VALUES ($1, $2, $3, $4, $5, $6, $7)
        "#,
    )
    .bind(actor_id)
    .bind(event_id)
    .bind(action)
    .bind(entity_type)
    .bind(entity_id)
    .bind(ip_net)
    .bind(metadata)
    .execute(pool)
    .await;

    if let Err(err) = result {
        tracing::error!(error = %err, action = %action, "failed to write audit log");
    }
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub action: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Serialize, FromRow)]
pub struct AuditLogItem {
    pub id: i64,
    pub actor_id: Option<Uuid>,
    pub event_id: Option<Uuid>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<String>,
    pub metadata: Value,
    pub created_at: DateTime<Utc>,
}

pub async fn list_audit_logs(
    State(state): State<AppState>,
    auth_session: axum_login::AuthSession<PgAuthBackend>,
    session: Session,
    Query(params): Query<AuditQuery>,
) -> Result<Json<Vec<AuditLogItem>>, AppError> {
    let _admin = require_super_admin(&auth_session, &session).await?;

    let limit = params.limit.unwrap_or(50).clamp(1, 200);
    let offset = params.offset.unwrap_or(0).max(0);

    // Whitelisted sort columns and directions to prevent SQL injection.
    let sort_col = match params.sort.as_deref() {
        Some("action") => "action",
        Some("entity_type") => "entity_type",
        _ => "created_at",
    };
    let sort_dir = match params.dir.as_deref() {
        Some(d) if d.eq_ignore_ascii_case("asc") => "ASC",
        _ => "DESC",
    };

    let mut qb = QueryBuilder::new(
        "SELECT id, actor_id, event_id, action, entity_type, entity_id, metadata, created_at FROM audit_logs WHERE 1=1",
    );

    if let Some(action) = params.action.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if action.len() > 80 {
            return Err(AppError::BadRequest("Filter action terlalu panjang".to_string()));
        }
        qb.push(" AND action = ").push_bind(action.to_string());
    }

    qb.push(" ORDER BY ")
        .push(sort_col)
        .push(" ")
        .push(sort_dir)
        .push(" LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);

    let rows: Vec<AuditLogItem> = qb.build_query_as().fetch_all(&state.pool).await?;
    Ok(Json(rows))
}
