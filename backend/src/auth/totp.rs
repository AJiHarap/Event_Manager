use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use qrcode::render::svg;
use qrcode::QrCode;
use rand::RngCore;
use totp_rs::{Algorithm, Secret, TOTP};

use crate::error::AppError;

const NONCE_LEN: usize = 12;
const ISSUER: &str = "Meja Tamu";

pub fn generate_secret_bytes() -> Vec<u8> {
    let mut buf = vec![0u8; 20];
    OsRng.fill_bytes(&mut buf);
    buf
}

pub fn encrypt_secret(key: &[u8; 32], plaintext: &[u8]) -> Result<Vec<u8>, AppError> {
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| AppError::internal_msg("invalid totp encryption key"))?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let mut ciphertext = cipher
        .encrypt(nonce, plaintext)
        .map_err(|_| AppError::internal_msg("totp encrypt failed"))?;
    let mut out = Vec::with_capacity(NONCE_LEN + ciphertext.len());
    out.extend_from_slice(&nonce_bytes);
    out.append(&mut ciphertext);
    Ok(out)
}

pub fn decrypt_secret(key: &[u8; 32], payload: &[u8]) -> Result<Vec<u8>, AppError> {
    if payload.len() <= NONCE_LEN {
        return Err(AppError::internal_msg("totp ciphertext truncated"));
    }
    let (nonce_bytes, ciphertext) = payload.split_at(NONCE_LEN);
    let cipher = Aes256Gcm::new_from_slice(key)
        .map_err(|_| AppError::internal_msg("invalid totp encryption key"))?;
    let nonce = Nonce::from_slice(nonce_bytes);
    cipher
        .decrypt(nonce, ciphertext)
        .map_err(|_| AppError::internal_msg("totp decrypt failed"))
}

fn build_totp(secret_bytes: &[u8], account_name: &str) -> Result<TOTP, AppError> {
    TOTP::new(
        Algorithm::SHA1,
        6,
        1,
        30,
        secret_bytes.to_vec(),
        Some(ISSUER.to_string()),
        account_name.to_string(),
    )
    .map_err(|_| AppError::internal_msg("totp build failed"))
}

pub fn verify_code(secret_bytes: &[u8], account_name: &str, code: &str) -> Result<bool, AppError> {
    let trimmed = code.trim();
    if trimmed.len() != 6 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(false);
    }
    let totp = build_totp(secret_bytes, account_name)?;
    totp.check_current(trimmed)
        .map_err(|_| AppError::internal_msg("totp clock error"))
}

pub struct TotpSetupPayload {
    pub manual_secret_base32: String,
    pub otpauth_uri: String,
    pub qr_svg: String,
}

pub fn build_setup_payload(
    secret_bytes: &[u8],
    account_name: &str,
) -> Result<TotpSetupPayload, AppError> {
    let totp = build_totp(secret_bytes, account_name)?;
    let otpauth_uri = totp.get_url();
    let manual_secret_base32 = Secret::Raw(secret_bytes.to_vec()).to_encoded().to_string();
    let code = QrCode::new(otpauth_uri.as_bytes())
        .map_err(|_| AppError::internal_msg("qr generation failed"))?;
    let qr_svg = code
        .render::<svg::Color<'_>>()
        .min_dimensions(200, 200)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build();

    Ok(TotpSetupPayload {
        manual_secret_base32,
        otpauth_uri,
        qr_svg,
    })
}

pub fn encode_b64(bytes: &[u8]) -> String {
    BASE64.encode(bytes)
}

pub fn decode_b64(raw: &str) -> Result<Vec<u8>, AppError> {
    BASE64
        .decode(raw)
        .map_err(|_| AppError::internal_msg("invalid base64 in session"))
}
