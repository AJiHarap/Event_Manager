#![forbid(unsafe_code)]

use std::env;
use std::net::SocketAddr;
use tracing_subscriber::EnvFilter;

use meja_tamu_backend::auth::{hash_password, validate_username, ROLE_SUPER_ADMIN};
use meja_tamu_backend::config::AppConfig;
use meja_tamu_backend::db::{create_pool, run_migrations};
use meja_tamu_backend::middleware::RateLimiter;
use meja_tamu_backend::{build_app, migrate_session_store, AppState};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let migrate_only = env::args().any(|arg| arg == "--migrate-only");
    let bootstrap_admin = env::args().any(|arg| arg == "--bootstrap-super-admin");

    let config = AppConfig::from_env()?;
    let pool = create_pool(&config.database_url).await?;

    if migrate_only || config.run_migrations {
        run_migrations(&pool).await?;
    }
    if migrate_only {
        migrate_session_store(&pool).await?;
        tracing::info!("Migrasi database dan tabel sesi selesai.");
        return Ok(());
    }

    if bootstrap_admin {
        bootstrap_super_admin(&pool).await?;
        return Ok(());
    }

    let state = AppState {
        pool,
        config: config.clone(),
        rate_limiter: RateLimiter::new(50_000),
    };

    let app = build_app(state).await?;
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    tracing::info!(addr = %config.bind_addr, "Meja Tamu backend listening");

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;

    Ok(())
}

async fn bootstrap_super_admin(pool: &sqlx::PgPool) -> Result<(), Box<dyn std::error::Error>> {
    let username = env::var("BOOTSTRAP_ADMIN_USERNAME")
        .map_err(|_| "BOOTSTRAP_ADMIN_USERNAME wajib diisi")?;
    let username = validate_username(&username)?;
    let full_name = env::var("BOOTSTRAP_ADMIN_FULL_NAME")
        .unwrap_or_else(|_| "Super Admin Meja Tamu".to_string());
    let password = env::var("BOOTSTRAP_ADMIN_PASSWORD")
        .map_err(|_| "BOOTSTRAP_ADMIN_PASSWORD wajib diisi")?;
    let password_hash = hash_password(&password)?;

    let existing: Option<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM users WHERE role_id = $1 LIMIT 1")
            .bind(ROLE_SUPER_ADMIN)
            .fetch_optional(pool)
            .await?;

    if existing.is_some() {
        tracing::info!("Super admin sudah ada di database; bootstrap dilewati.");
        return Ok(());
    }

    sqlx::query(
        r#"
        INSERT INTO users (role_id, username, full_name, password_hash, must_change_pw)
        VALUES ($1, $2, $3, $4, FALSE)
        "#,
    )
    .bind(ROLE_SUPER_ADMIN)
    .bind(&username)
    .bind(full_name.trim())
    .bind(&password_hash)
    .execute(pool)
    .await?;

    tracing::info!(username = %username, "Super admin berhasil dibuat. Aktifkan 2FA saat login pertama.");
    Ok(())
}

async fn shutdown_signal() {
    let _ = tokio::signal::ctrl_c().await;
    tracing::info!("Sinyal berhenti diterima, menutup server...");
}
