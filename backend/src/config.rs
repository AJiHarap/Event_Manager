use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use std::env;
use std::net::SocketAddr;

#[derive(Clone)]
pub struct AppConfig {
    pub bind_addr: SocketAddr,
    pub database_url: String,
    pub frontend_origin: String,
    pub session_key: Vec<u8>,
    pub totp_enc_key: [u8; 32],
    pub cookie_secure: bool,
    pub run_migrations: bool,
    pub rate_limit_login_per_min: u32,
    pub rate_limit_totp_per_min: u32,
    pub rate_limit_code_lookup_per_min: u32,
}

impl AppConfig {
    pub fn from_env() -> Result<Self, String> {
        let bind_raw = match env::var("BIND_ADDR") {
            Ok(v) if !v.trim().is_empty() => v,
            _ => match env::var("PORT") {
                Ok(port) if !port.trim().is_empty() => format!("0.0.0.0:{}", port.trim()),
                _ => "127.0.0.1:8080".to_string(),
            },
        };
        let bind_addr: SocketAddr = bind_raw
            .parse()
            .map_err(|_| "BIND_ADDR tidak valid".to_string())?;

        let database_url = env::var("DATABASE_URL")
            .map_err(|_| "DATABASE_URL wajib diisi".to_string())?;

        let frontend_origin = env::var("FRONTEND_ORIGIN")
            .unwrap_or_else(|_| "http://localhost:5173".to_string());

        let session_secret = env::var("SESSION_SECRET")
            .map_err(|_| "SESSION_SECRET wajib diisi".to_string())?;
        if session_secret.len() < 32 {
            return Err("SESSION_SECRET minimal 32 karakter".to_string());
        }
        let session_key = session_secret.into_bytes();

        let totp_key_b64 = env::var("TOTP_ENC_KEY")
            .map_err(|_| "TOTP_ENC_KEY wajib diisi (32 byte base64)".to_string())?;
        let totp_key_vec = BASE64
            .decode(totp_key_b64.trim())
            .map_err(|_| "TOTP_ENC_KEY harus berupa base64 yang valid".to_string())?;
        let totp_enc_key: [u8; 32] = totp_key_vec
            .try_into()
            .map_err(|_| "TOTP_ENC_KEY harus tepat 32 byte setelah decode base64".to_string())?;

        let cookie_secure = env::var("COOKIE_SECURE")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "1" | "yes"))
            .unwrap_or(true);

        let run_migrations = env::var("RUN_MIGRATIONS")
            .map(|v| !matches!(v.to_ascii_lowercase().as_str(), "false" | "0" | "no"))
            .unwrap_or(true);

        let rate_limit_login_per_min = parse_u32_env("RATE_LIMIT_LOGIN_PER_MIN", 10)?;
        let rate_limit_totp_per_min = parse_u32_env("RATE_LIMIT_TOTP_PER_MIN", 10)?;
        let rate_limit_code_lookup_per_min = parse_u32_env("RATE_LIMIT_CODE_LOOKUP_PER_MIN", 20)?;

        Ok(Self {
            bind_addr,
            database_url,
            frontend_origin,
            session_key,
            totp_enc_key,
            cookie_secure,
            run_migrations,
            rate_limit_login_per_min,
            rate_limit_totp_per_min,
            rate_limit_code_lookup_per_min,
        })
    }
}

fn parse_u32_env(name: &str, default: u32) -> Result<u32, String> {
    match env::var(name) {
        Ok(raw) => raw
            .parse::<u32>()
            .ok()
            .filter(|v| *v > 0)
            .ok_or_else(|| format!("{name} harus berupa bilangan bulat positif")),
        Err(_) => Ok(default),
    }
}
