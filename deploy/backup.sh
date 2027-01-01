#!/usr/bin/env bash
set -euo pipefail

# Encrypted PostgreSQL backup script using `age`.
# Set AGE_RECIPIENT to your backup public key (age1...).
# Example cron: 0 2 * * * /opt/meja-tamu/deploy/backup.sh

: "${DATABASE_URL:?DATABASE_URL is required}"
: "${AGE_RECIPIENT:?AGE_RECIPIENT (age public key) is required}"

BACKUP_DIR="${BACKUP_DIR:-/var/backups/meja-tamu}"
RETENTION_DAYS="${RETENTION_DAYS:-30}"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
OUT_FILE="${BACKUP_DIR}/meja_tamu_${STAMP}.dump.age"

mkdir -p "$BACKUP_DIR"
pg_dump --format=custom --no-owner "$DATABASE_URL" | age -r "$AGE_RECIPIENT" -o "$OUT_FILE"
chmod 600 "$OUT_FILE"

find "$BACKUP_DIR" -name 'meja_tamu_*.dump.age' -mtime "+${RETENTION_DAYS}" -delete
echo "Backup terenkripsi selesai: $OUT_FILE"
