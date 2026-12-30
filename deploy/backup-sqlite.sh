#!/usr/bin/env bash
# Back up the Kinworth ledger and its envelope key file while the server
# keeps running.
#
# The ledger is a SQLCipher file, so sqlite3 cannot back it up without the key.
# This script copies the encrypted database, then its write-ahead log (WAL), and
# checks that the server moved no data between the two in the meantime. If it
# did, the copy starts over. SQLite applies the WAL when the backup is opened.

set -euo pipefail
umask 077

DB_PATH="${KINWORTH_DB_PATH:-/var/lib/kinworth/kinworth.db}"
BACKUP_DIR="${KINWORTH_BACKUP_DIR:-/var/lib/kinworth/backups}"
KEEP="${KINWORTH_BACKUP_KEEP:-14}"
KEY_PATH="$(dirname "$DB_PATH")/kinworth.key.json"
ATTEMPTS=20

if [[ ! -f "$DB_PATH" ]]; then
  echo "Ledger not found: $DB_PATH" >&2
  exit 1
fi
if [[ ! "$KEEP" =~ ^[1-9][0-9]*$ ]]; then
  echo "KINWORTH_BACKUP_KEEP must be a positive number, got: $KEEP" >&2
  exit 1
fi

mkdir -p "$BACKUP_DIR"
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
TARGET_DIR="$BACKUP_DIR/kinworth-$STAMP"
PARTIAL_DIR="$(mktemp -d "$BACKUP_DIR/.partial-XXXXXX")"
trap 'rm -rf -- "$PARTIAL_DIR"' EXIT
COPY="$PARTIAL_DIR/kinworth.db"

# The WAL header changes whenever SQLite starts the log over.
wal_header() {
  if [[ -f "$1" ]]; then
    head -c 32 -- "$1" | od -An -v -tx1
  fi
}

# Copy the database first and the WAL second. The pair fits together when the
# database did not change until the WAL was copied, and the WAL is still the
# same log. Frames added to the WAL meanwhile do no harm.
copy_ledger() {
  rm -f -- "$COPY" "$COPY-wal"
  cp -- "$DB_PATH" "$COPY"
  if [[ -f "$DB_PATH-wal" ]]; then
    cp -- "$DB_PATH-wal" "$COPY-wal" 2>/dev/null || return 1
  fi
  cmp -s -- "$DB_PATH" "$COPY" || return 1
  [[ "$(wal_header "$DB_PATH-wal")" == "$(wal_header "$COPY-wal")" ]]
}

attempt=1
until copy_ledger; do
  if (( attempt >= ATTEMPTS )); then
    echo "The ledger kept changing. Try again, or stop the server first." >&2
    exit 1
  fi
  attempt=$((attempt + 1))
  sleep 0.5
done

if [[ -f "$KEY_PATH" ]]; then
  cp -- "$KEY_PATH" "$PARTIAL_DIR/kinworth.key.json"
else
  echo "No key file next to the ledger. With OpenBao, back up its vault key too." >&2
fi
sync
mv -T -- "$PARTIAL_DIR" "$TARGET_DIR"
echo "Wrote $TARGET_DIR"

# The server keeps its own backups, kinworth-backup-*.tar, in the same folder.
mapfile -t OLD < <(ls -1dt "$BACKUP_DIR"/kinworth-[0-9]*Z 2>/dev/null || true)
if (( ${#OLD[@]} > KEEP )); then
  for stale in "${OLD[@]:KEEP}"; do
    rm -rf -- "$stale"
  done
fi
