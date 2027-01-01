#![forbid(unsafe_code)]

pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod middleware;
pub mod routes;
pub mod services;

use axum::http::{header, HeaderValue, Method};
use axum::routing::{get, patch, post, put};
use axum::{middleware as axum_mw, Router};
use axum_login::AuthManagerLayerBuilder;
use sha2::{Digest, Sha512};
use sqlx::PgPool;
use tower_http::cors::CorsLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::trace::TraceLayer;
use tower_sessions::cookie::{Key, SameSite};
use tower_sessions::{Expiry, SessionManagerLayer};
use tower_sessions_sqlx_store::PostgresStore;
use time::Duration;

use crate::auth::backend::PgAuthBackend;
use crate::config::AppConfig;
use crate::middleware::{security_headers, RateLimiter};
use crate::routes::{
    audit, auth as auth_routes, checkins, events, guests, health, invitations, seating, users,
    venues,
};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: AppConfig,
    pub rate_limiter: RateLimiter,
}

pub async fn migrate_session_store(pool: &PgPool) -> Result<(), String> {
    let session_store = PostgresStore::new(pool.clone());
    session_store
        .migrate()
        .await
        .map_err(|err| format!("Gagal migrasi tabel sesi: {err}"))
}

pub async fn build_app(state: AppState) -> Result<Router, String> {
    let session_store = PostgresStore::new(state.pool.clone());
    if state.config.run_migrations {
        session_store
            .migrate()
            .await
            .map_err(|err| format!("Gagal migrasi tabel sesi: {err}"))?;
    }

    let digest = Sha512::digest(&state.config.session_key);
    let signing_key = Key::from(&digest);
    let session_layer = SessionManagerLayer::new(session_store)
        .with_name("meja_tamu_sid")
        .with_http_only(true)
        .with_secure(state.config.cookie_secure)
        .with_same_site(SameSite::Lax)
        .with_expiry(Expiry::OnInactivity(Duration::hours(8)))
        .with_signed(signing_key);

    let auth_backend = PgAuthBackend::new(state.pool.clone());
    let auth_layer = AuthManagerLayerBuilder::new(auth_backend, session_layer).build();

    let origin = HeaderValue::from_str(&state.config.frontend_origin)
        .map_err(|_| "FRONTEND_ORIGIN tidak valid".to_string())?;
    let cors = CorsLayer::new()
        .allow_origin(origin)
        .allow_credentials(true)
        .allow_methods([Method::GET, Method::POST, Method::PATCH, Method::PUT, Method::DELETE])
        .allow_headers([header::CONTENT_TYPE, header::HeaderName::from_static("x-csrf-token")]);

    let api = Router::new()
        .route("/health", get(health::health_check))
        .route("/auth/login", post(auth_routes::login))
        .route("/auth/logout", post(auth_routes::logout))
        .route("/auth/me", get(auth_routes::me))
        .route("/auth/totp/setup", post(auth_routes::totp_setup))
        .route("/auth/totp/confirm", post(auth_routes::totp_confirm))
        .route("/auth/totp/verify", post(auth_routes::totp_verify))
        .route("/auth/change-password", post(auth_routes::change_password))
        .route("/users", get(users::list_users).post(users::create_user))
        .route("/users/{id}", patch(users::update_user))
        .route("/users/{id}/events", put(users::replace_user_events))
        .route("/audit-logs", get(audit::list_audit_logs))
        .route("/rooms", get(events::list_room_options))
        .route("/hotels", get(venues::list_hotels).post(venues::create_hotel))
        .route("/hotels/{hotel_id}", patch(venues::update_hotel).delete(venues::delete_hotel))
        .route("/hotels/{hotel_id}/rooms", post(venues::create_room))
        .route("/rooms/{room_id}", patch(venues::update_room).delete(venues::delete_room))
        .route("/rooms/{room_id}/templates", get(seating::list_room_templates))
        .route("/events", get(events::list_events).post(events::create_event))
        .route("/events/lookup", post(events::lookup_event_by_code))
        .route("/events/{event_id}", get(events::get_event).patch(events::update_event))
        .route("/events/{event_id}/duplicate", post(events::duplicate_event))
        .route("/events/{event_id}/archive", post(events::archive_event))
        .route("/events/{event_id}/seating", get(seating::get_seating))
        .route("/events/{event_id}/stage", put(seating::update_stage))
        .route("/events/{event_id}/tables", post(seating::create_table))
        .route(
            "/events/{event_id}/tables/{table_id}",
            patch(seating::update_table).delete(seating::delete_table),
        )
        .route("/events/{event_id}/seats/assign", post(seating::assign_seat))
        .route("/events/{event_id}/seats/auto-assign", post(seating::auto_assign_seats))
        .route("/events/{event_id}/save-template", post(seating::save_layout_template))
        .route(
            "/events/{event_id}/invitation-design",
            get(invitations::get_design).put(invitations::update_design),
        )
        .route(
            "/events/{event_id}/invitations/batch",
            get(invitations::get_batch_invitations),
        )
        .route(
            "/events/{event_id}/checkins",
            get(checkins::get_checkins).post(checkins::perform_checkin),
        )
        .route(
            "/events/{event_id}/checkins/{guest_id}",
            axum::routing::delete(checkins::undo_checkin),
        )
        .route("/events/{event_id}/guests", get(guests::list_guests).post(guests::create_guest))
        .route(
            "/events/{event_id}/guests/import",
            post(guests::import_guests).layer(RequestBodyLimitLayer::new(6 * 1024 * 1024)),
        )
        .route("/events/{event_id}/guests/purge-expired", axum::routing::delete(guests::purge_expired_guests))
        .route(
            "/events/{event_id}/guests/{guest_id}",
            patch(guests::update_guest).delete(guests::delete_guest),
        );

    let router = Router::new()
        .nest("/api", api)
        .with_state(state)
        .layer(auth_layer)
        .layer(cors)
        .layer(RequestBodyLimitLayer::new(2 * 1024 * 1024)) // 2 MiB default for JSON endpoints
        .layer(TraceLayer::new_for_http())
        .layer(axum_mw::from_fn(security_headers));

    Ok(router)
}
