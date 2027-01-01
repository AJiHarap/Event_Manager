//! Phase 2 security & validation tests (events, guests, Excel/CSV import).

use meja_tamu_backend::routes::events::{generate_event_code, validate_event_code};
use meja_tamu_backend::services::guest_import::{
    generate_invitation_code, generate_qr_token, normalize_category, parse_guest_import,
    validate_guest_upload_filename,
};
use std::collections::HashSet;

#[test]
fn event_code_validation_blocks_sqli_and_accepts_valid_codes() {
    assert!(validate_event_code("MT-123' OR '1'='1").is_err());
    assert!(validate_event_code("MT;DROP TABLE").is_err());
    assert!(validate_event_code("ab").is_err());
    assert_eq!(validate_event_code(" mt-vip_2026 ").ok().as_deref(), Some("MT-VIP_2026"));

    let generated = generate_event_code();
    assert!(validate_event_code(&generated).is_ok());
}

#[test]
fn qr_tokens_are_unique_long_and_opaque() {
    let mut set = HashSet::new();
    for _ in 0..200 {
        let tok = generate_qr_token();
        assert!(tok.len() >= 43); // 256-bit base64url no pad
        assert!(set.insert(tok));
    }

    let code = generate_invitation_code();
    assert!(code.starts_with("T-"));
    assert_eq!(code.len(), 8);
}

#[test]
fn category_normalization_whitelists_values() {
    assert_eq!(normalize_category("VVIP").ok().as_deref(), Some("vvip"));
    assert_eq!(normalize_category("vip").ok().as_deref(), Some("vip"));
    assert_eq!(normalize_category("Reguler").ok().as_deref(), Some("regular"));
    assert_eq!(normalize_category("panitia").ok().as_deref(), Some("committee"));
    assert!(normalize_category("regular' OR 1=1--").is_err());
}

#[test]
fn upload_validation_rejects_disguised_files_and_bad_extensions() {
    // Disguised executable renamed to .xlsx
    assert!(validate_guest_upload_filename("tamu.xlsx", b"MZ\x90\x00fake").is_err());
    // Disguised binary renamed to .csv
    assert!(validate_guest_upload_filename("tamu.csv", b"nama\nfoo\x00bar").is_err());
    // Unsupported extension (e.g. HTML/SVG XSS risk)
    assert!(validate_guest_upload_filename("tamu.html", b"<script>alert(1)</script>").is_err());
    assert!(validate_guest_upload_filename("tamu.svg", b"<svg></svg>").is_err());
    // Empty file
    assert!(validate_guest_upload_filename("tamu.csv", b"").is_err());
}

#[test]
fn csv_guest_import_parses_valid_and_flags_bad_rows() {
    let csv_data = "\
nama_lengkap,instansi,kategori,telepon,catatan
Budi Santoso,Bank Bengkulu,vvip,08123456789,Meja depan
Siti Rahma,OJK Bengkulu,VIP,,
,Instansi Tanpa Nama,regular,,
Tamu Aneh,Bank X,sql_injection_cat,,
' OR '1'='1' --,Bank Uji,regular,,
";

    let parsed = parse_guest_import("tamu.csv", csv_data.as_bytes()).expect("parse ok");
    assert_eq!(parsed.valid_rows.len(), 3); // Literal SQLi string is stored safely as data, not SQL
    assert_eq!(parsed.errors.len(), 2); // Missing name + invalid category
    assert_eq!(parsed.valid_rows[0].category, "vvip");
    assert_eq!(parsed.valid_rows[1].category, "vip");
}
