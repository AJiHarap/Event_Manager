//! Phase 1 security & authorization tests.
//!
//! Pure unit tests run with `cargo test`.
//! Database-backed integration tests require `TEST_DATABASE_URL` pointing to a
//! disposable PostgreSQL database and run automatically when that env var is set.

use meja_tamu_backend::auth::{
    hash_password, validate_password_policy, validate_username, verify_password, Role,
};
use meja_tamu_backend::auth::totp::{decrypt_secret, encrypt_secret, generate_secret_bytes, verify_code};
use meja_tamu_backend::middleware::RateLimiter;
use std::net::IpAddr;
use std::time::Duration;

#[test]
fn password_policy_rejects_weak_and_accepts_strong() {
    assert!(validate_password_policy("short1A").is_err());
    assert!(validate_password_policy("alllowercase123").is_err());
    assert!(validate_password_policy("ALLUPPERCASE123").is_err());
    assert!(validate_password_policy("NoDigitsHereAA").is_err());
    assert!(validate_password_policy("Bengkulu2026!").is_ok());
}

#[test]
fn password_hash_uses_argon2id_and_verifies() {
    let hash = hash_password("BankBengkulu2026").expect("valid password hashes");
    assert!(hash.starts_with("$argon2id$"));
    assert!(verify_password("BankBengkulu2026", &hash));
    assert!(!verify_password("WrongPassword1", &hash));
}

#[test]
fn username_validation_blocks_sql_injection_characters() {
    assert!(validate_username("admin' OR '1'='1").is_err());
    assert!(validate_username("admin; DROP TABLE users;--").is_err());
    assert!(validate_username("ab").is_err());
    assert_eq!(validate_username(" Admin.VIP_01 ").ok().as_deref(), Some("admin.vip_01"));
}

#[test]
fn role_2fa_requirement_is_enforced_for_admins() {
    assert!(Role::SuperAdmin.requires_2fa());
    assert!(Role::Admin.requires_2fa());
    assert!(!Role::Staff.requires_2fa());
}

#[test]
fn totp_secret_roundtrip_encryption_and_bad_code_rejection() {
    let key = [7u8; 32];
    let secret = generate_secret_bytes();
    let enc = encrypt_secret(&key, &secret).expect("encrypt ok");
    assert_ne!(enc, secret);

    let dec = decrypt_secret(&key, &enc).expect("decrypt ok");
    assert_eq!(dec, secret);

    let wrong_key = [9u8; 32];
    assert!(decrypt_secret(&wrong_key, &enc).is_err());

    assert!(!verify_code(&secret, "admin", "abcdef").expect("non-digit rejected"));
    assert!(!verify_code(&secret, "admin", "12345").expect("short rejected"));
}

#[tokio::test]
async fn rate_limiter_blocks_after_threshold() {
    let limiter = RateLimiter::new(100);
    let ip: IpAddr = "127.0.0.1".parse().expect("valid ip");
    for _ in 0..3 {
        assert!(limiter.check("login", ip, 3, Duration::from_secs(60)).await.is_ok());
    }
    assert!(limiter.check("login", ip, 3, Duration::from_secs(60)).await.is_err());
}

#[cfg(test)]
mod db_integration {
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use http_body_util::BodyExt;
    use meja_tamu_backend::auth::{hash_password, ROLE_ADMIN, ROLE_STAFF, ROLE_SUPER_ADMIN};
    use meja_tamu_backend::config::AppConfig;
    use meja_tamu_backend::db::{create_pool, run_migrations};
    use meja_tamu_backend::middleware::RateLimiter;
    use meja_tamu_backend::{build_app, AppState};
    use serde_json::{json, Value};
    use std::net::SocketAddr;
    use tower::ServiceExt;

    async fn setup_test_app() -> Option<(axum::Router, sqlx::PgPool)> {
        let db_url = std::env::var("TEST_DATABASE_URL").ok()?;
        let pool = create_pool(&db_url).await.expect("connect test db");
        run_migrations(&pool).await.expect("run migrations");

        // Clean users/audit/sessions between runs
        sqlx::query("DELETE FROM audit_logs").execute(&pool).await.expect("clean audit");
        sqlx::query("DELETE FROM users").execute(&pool).await.expect("clean users");

        let config = AppConfig {
            bind_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
            database_url: db_url,
            frontend_origin: "http://localhost:5173".to_string(),
            session_key: b"test_session_key_that_is_at_least_32_bytes_long!!".to_vec(),
            totp_enc_key: [42u8; 32],
            cookie_secure: false,
            run_migrations: true,
            rate_limit_login_per_min: 10,
            rate_limit_totp_per_min: 10,
            rate_limit_code_lookup_per_min: 20,
        };

        let state = AppState {
            pool: pool.clone(),
            config,
            rate_limiter: RateLimiter::new(1000),
        };
        let app = build_app(state).await.expect("build app");
        Some((app, pool))
    }

    async fn insert_user(pool: &sqlx::PgPool, role_id: i16, username: &str, pw: &str) {
        let hash = hash_password(pw).expect("hash");
        sqlx::query(
            "INSERT INTO users (role_id, username, full_name, password_hash) VALUES ($1, $2, $3, $4)",
        )
        .bind(role_id)
        .bind(username)
        .bind(username)
        .bind(hash)
        .execute(pool)
        .await
        .expect("insert user");
    }

    fn extract_cookie(res: &axum::response::Response) -> String {
        res.headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .and_then(|raw| raw.split(';').next())
            .unwrap_or("")
            .to_string()
    }

    #[tokio::test]
    async fn unauth_sqli_role_and_csrf_guards() {
        let Some((app, pool)) = setup_test_app().await else {
            return;
        };

        insert_user(&pool, ROLE_SUPER_ADMIN, "boss", "SuperSecret2026").await;
        insert_user(&pool, ROLE_ADMIN, "evtadmin", "EventAdmin2026").await;
        insert_user(&pool, ROLE_STAFF, "checkin1", "CheckInStaff2026").await;

        // 1. Unauthenticated access must return 401
        let res = app
            .clone()
            .oneshot(Request::builder().uri("/api/users").body(Body::empty()).expect("req"))
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 2. SQL injection on login must fail safely with 401
        let sqli_body = json!({ "username": "boss' OR '1'='1' --", "password": "wrong" });
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(sqli_body.to_string()))
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 3. Security headers present
        assert_eq!(
            res.headers().get(header::X_CONTENT_TYPE_OPTIONS).and_then(|v| v.to_str().ok()),
            Some("nosniff")
        );
        assert_eq!(
            res.headers().get(header::X_FRAME_OPTIONS).and_then(|v| v.to_str().ok()),
            Some("DENY")
        );

        // 4. Staff cannot access /api/users (403)
        let staff_login = json!({ "username": "checkin1", "password": "CheckInStaff2026" });
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(staff_login.to_string()))
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let staff_cookie = extract_cookie(&res);
        let set_cookie_raw = res
            .headers()
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(set_cookie_raw.to_ascii_lowercase().contains("httponly"));
        assert!(set_cookie_raw.to_ascii_lowercase().contains("samesite=lax"));

        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/users")
                    .header(header::COOKIE, &staff_cookie)
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // 5. Admin without completed 2FA cannot access /api/users (403)
        let admin_login = json!({ "username": "evtadmin", "password": "EventAdmin2026" });
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(admin_login.to_string()))
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let admin_cookie = extract_cookie(&res);
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        let me_json: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(me_json["mfa_setup_required"], true);
        assert_eq!(me_json["mfa_verified"], false);

        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/users")
                    .header(header::COOKIE, &admin_cookie)
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        // 6. Logout without CSRF header must fail with 403
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/auth/logout")
                    .header(header::COOKIE, &staff_cookie)
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }
}
