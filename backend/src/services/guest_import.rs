use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use calamine::{open_workbook_auto_from_rs, Data, Reader};
use rand::rngs::OsRng;
use rand::RngCore;
use serde::Serialize;
use std::io::Cursor;

use crate::error::AppError;

pub const MAX_IMPORT_BYTES: usize = 5 * 1024 * 1024; // 5 MiB
pub const MAX_IMPORT_ROWS: usize = 5_000;

#[derive(Debug, Clone)]
pub struct ParsedGuestRow {
    pub row_number: usize,
    pub full_name: String,
    pub institution: Option<String>,
    pub category: String,
    pub phone: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ImportRowError {
    pub row: usize,
    pub message: String,
}

#[derive(Debug)]
pub struct ParsedGuestImport {
    pub valid_rows: Vec<ParsedGuestRow>,
    pub errors: Vec<ImportRowError>,
}

/// Generates a 256-bit CSPRNG opaque token for QR codes (contains zero PII).
pub fn generate_qr_token() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Generates a short human-readable invitation code (e.g. "T-7K4M9P").
pub fn generate_invitation_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 6];
    OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(8);
    out.push_str("T-");
    for b in bytes {
        out.push(ALPHABET[(b as usize) % ALPHABET.len()] as char);
    }
    out
}

pub fn normalize_category(raw: &str) -> Result<String, AppError> {
    let cleaned = raw.trim().to_ascii_lowercase();
    match cleaned.as_str() {
        "" | "regular" | "reguler" | "umum" => Ok("regular".to_string()),
        "vvip" => Ok("vvip".to_string()),
        "vip" => Ok("vip".to_string()),
        "media" | "pers" => Ok("media".to_string()),
        "committee" | "panitia" => Ok("committee".to_string()),
        _ => Err(AppError::BadRequest(format!(
            "Kategori tamu tidak valid: '{raw}'. Gunakan: vvip, vip, regular, media, atau committee"
        ))),
    }
}

pub fn validate_guest_upload_filename(filename: &str, bytes: &[u8]) -> Result<ImportFormat, AppError> {
    if bytes.is_empty() {
        return Err(AppError::BadRequest("File import kosong".to_string()));
    }
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(AppError::BadRequest(
            "Ukuran file melebihi batas maksimum 5 MB".to_string(),
        ));
    }

    let lower = filename.trim().to_ascii_lowercase();
    if lower.ends_with(".csv") {
        // Basic binary rejection: reject NUL bytes in CSV uploads
        if bytes.iter().take(4096).any(|b| *b == 0) {
            return Err(AppError::BadRequest("File CSV tidak valid".to_string()));
        }
        return Ok(ImportFormat::Csv);
    }

    if lower.ends_with(".xlsx") {
        // XLSX is a ZIP container: magic bytes PK\x03\x04
        if bytes.len() < 4 || &bytes[..4] != b"PK\x03\x04" {
            return Err(AppError::BadRequest(
                "Isi file .xlsx tidak sesuai format Excel yang valid".to_string(),
            ));
        }
        return Ok(ImportFormat::Excel);
    }

    if lower.ends_with(".xls") {
        // Legacy OLE2 Compound Document magic bytes
        const OLE_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        if bytes.len() < 8 || bytes[..8] != OLE_MAGIC {
            return Err(AppError::BadRequest(
                "Isi file .xls tidak sesuai format Excel yang valid".to_string(),
            ));
        }
        return Ok(ImportFormat::Excel);
    }

    Err(AppError::BadRequest(
        "Format file tidak didukung. Gunakan .xlsx, .xls, atau .csv khusus data tamu".to_string(),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFormat {
    Csv,
    Excel,
}

#[derive(Default)]
struct ColumnMap {
    full_name: Option<usize>,
    institution: Option<usize>,
    category: Option<usize>,
    phone: Option<usize>,
    notes: Option<usize>,
}

fn map_headers(headers: &[String]) -> Result<ColumnMap, AppError> {
    let mut map = ColumnMap::default();
    for (idx, raw) in headers.iter().enumerate() {
        let h = raw.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        match h.as_str() {
            "nama_lengkap" | "nama" | "full_name" | "name" | "nama_tamu" => map.full_name = Some(idx),
            "instansi" | "bank" | "organisasi" | "institution" | "perusahaan" => {
                map.institution = Some(idx)
            }
            "kategori" | "category" | "tipe" | "status_vip" => map.category = Some(idx),
            "telepon" | "no_hp" | "hp" | "phone" | "wa" | "whatsapp" => map.phone = Some(idx),
            "catatan" | "notes" | "keterangan" => map.notes = Some(idx),
            _ => {}
        }
    }

    if map.full_name.is_none() {
        return Err(AppError::BadRequest(
            "Kolom wajib 'nama_lengkap' (atau 'nama') tidak ditemukan pada baris header"
                .to_string(),
        ));
    }

    Ok(map)
}

fn clean_opt(raw: Option<&str>, max_len: usize) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(max_len).collect())
}

fn process_row(
    row_number: usize,
    cells: &[String],
    map: &ColumnMap,
) -> Result<Option<ParsedGuestRow>, ImportRowError> {
    let get = |idx: Option<usize>| idx.and_then(|i| cells.get(i)).map(String::as_str);

    // Skip completely empty rows silently.
    if cells.iter().all(|c| c.trim().is_empty()) {
        return Ok(None);
    }

    let full_name = get(map.full_name).map(str::trim).unwrap_or("");
    if full_name.is_empty() {
        return Err(ImportRowError {
            row: row_number,
            message: "Nama lengkap wajib diisi".to_string(),
        });
    }
    if full_name.chars().count() > 150 {
        return Err(ImportRowError {
            row: row_number,
            message: "Nama lengkap maksimal 150 karakter".to_string(),
        });
    }

    let cat_raw = get(map.category).unwrap_or("regular");
    let category = normalize_category(cat_raw).map_err(|_| ImportRowError {
        row: row_number,
        message: format!("Kategori tidak valid: '{cat_raw}'"),
    })?;

    Ok(Some(ParsedGuestRow {
        row_number,
        full_name: full_name.to_string(),
        institution: clean_opt(get(map.institution), 150),
        category,
        phone: clean_opt(get(map.phone), 40),
        notes: clean_opt(get(map.notes), 500),
    }))
}

pub fn parse_guest_import(filename: &str, bytes: &[u8]) -> Result<ParsedGuestImport, AppError> {
    let format = validate_guest_upload_filename(filename, bytes)?;
    match format {
        ImportFormat::Csv => parse_csv(bytes),
        ImportFormat::Excel => parse_excel(bytes),
    }
}

fn parse_csv(bytes: &[u8]) -> Result<ParsedGuestImport, AppError> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .trim(csv::Trim::All)
        .from_reader(Cursor::new(bytes));

    let headers: Vec<String> = reader
        .headers()
        .map_err(|_| AppError::BadRequest("Header CSV tidak dapat dibaca".to_string()))?
        .iter()
        .map(ToString::to_string)
        .collect();
    let map = map_headers(&headers)?;

    let mut valid_rows = Vec::new();
    let mut errors = Vec::new();

    for (idx, record) in reader.records().enumerate() {
        let row_number = idx + 2; // 1-indexed including header
        if idx >= MAX_IMPORT_ROWS {
            return Err(AppError::BadRequest(format!(
                "Jumlah baris melebihi batas maksimum {MAX_IMPORT_ROWS}"
            )));
        }
        match record {
            Ok(rec) => {
                let cells: Vec<String> = rec.iter().map(ToString::to_string).collect();
                match process_row(row_number, &cells, &map) {
                    Ok(Some(row)) => valid_rows.push(row),
                    Ok(None) => {}
                    Err(e) => errors.push(e),
                }
            }
            Err(_) => errors.push(ImportRowError {
                row: row_number,
                message: "Format baris CSV rusak".to_string(),
            }),
        }
    }

    Ok(ParsedGuestImport { valid_rows, errors })
}

fn cell_to_string(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 {
                format!("{:.0}", f)
            } else {
                f.to_string()
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => dt.to_string(),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.trim().to_string(),
        Data::Error(_) => String::new(),
    }
}

fn parse_excel(bytes: &[u8]) -> Result<ParsedGuestImport, AppError> {
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|_| AppError::BadRequest("File Excel tidak dapat dibuka atau rusak".to_string()))?;

    let first_sheet = workbook
        .sheet_names()
        .first()
        .cloned()
        .ok_or_else(|| AppError::BadRequest("File Excel tidak memiliki sheet".to_string()))?;

    let range = workbook
        .worksheet_range(&first_sheet)
        .map_err(|_| AppError::BadRequest("Sheet pertama tidak dapat dibaca".to_string()))?;

    let mut rows_iter = range.rows();
    let header_row = rows_iter
        .next()
        .ok_or_else(|| AppError::BadRequest("Sheet Excel kosong".to_string()))?;
    let headers: Vec<String> = header_row.iter().map(cell_to_string).collect();
    let map = map_headers(&headers)?;

    let mut valid_rows = Vec::new();
    let mut errors = Vec::new();

    for (idx, row) in rows_iter.enumerate() {
        let row_number = idx + 2;
        if idx >= MAX_IMPORT_ROWS {
            return Err(AppError::BadRequest(format!(
                "Jumlah baris melebihi batas maksimum {MAX_IMPORT_ROWS}"
            )));
        }
        let cells: Vec<String> = row.iter().map(cell_to_string).collect();
        match process_row(row_number, &cells, &map) {
            Ok(Some(parsed)) => valid_rows.push(parsed),
            Ok(None) => {}
            Err(e) => errors.push(e),
        }
    }

    Ok(ParsedGuestImport { valid_rows, errors })
}
