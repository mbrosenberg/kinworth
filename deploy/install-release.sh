#!/usr/bin/env bash
# Install or upgrade Kinworth on Raspberry Pi OS (ARM64) from a GitHub Release.
# The Pi does not need Rust or Node.js. Paths match deploy/kinworth.service.

set -euo pipefail

# GitHub repository to install from, as owner/name. A release tarball carries it
# in a file next to this script. In a clone it is read from the origin remote.
default_repository() {
  local dir url
  dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  if [[ -f "${dir}/repository" ]]; then
    head -n 1 "${dir}/repository"
    return
  fi
  # Reading the file avoids git's ownership check, which fails under sudo.
  url="$(git config --file "${dir}/../.git/config" remote.origin.url 2>/dev/null || true)"
  if [[ "${url}" =~ github\.com[:/]([^/]+/[^/]+)$ ]]; then
    printf '%s\n' "${BASH_REMATCH[1]%.git}"
  fi
}

REPO="${GITHUB_REPOSITORY:-$(default_repository)}"
SERVICE_NAME="kinworth.service"
SERVICE_USER="kinworth"
SERVICE_GROUP="kinworth"
DATA_DIR="/var/lib/kinworth"
DB_PATH="/var/lib/kinworth/kinworth.db"
BACKUP_DIR="/var/lib/kinworth/backups"
STATIC_DIR="/opt/kinworth/static"
OPT_DIR="/opt/kinworth"
BIN_PATH="/usr/local/bin/kinworth-server"
UNIT_PATH="/etc/systemd/system/kinworth.service"
ENV_PATH="/etc/kinworth.env"

WORKDIR=""
STAGED_STATIC=""
STAGED_BIN=""

usage() {
  cat <<'EOF'
Usage: sudo ./install-release.sh [latest|vX.Y.Z]

Install or upgrade Kinworth from a GitHub Release.

  latest     Install the latest GitHub Release (default)
  vX.Y.Z     Install a specific tag, for example v0.1.0

Download methods:
  gh release download, when the GitHub CLI is authenticated
  curl against the GitHub Releases API

Environment:
  GITHUB_TOKEN         Token with read access, needed for a private repository
  GITHUB_REPOSITORY    owner/name (default: the origin of this copy)
EOF
}

log() {
  printf '%s\n' "$*"
}

die() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

cleanup() {
  if [[ -n "${STAGED_BIN}" && -e "${STAGED_BIN}" ]]; then
    rm -f -- "${STAGED_BIN}"
  fi
  if [[ -n "${STAGED_STATIC}" && -d "${STAGED_STATIC}" ]]; then
    rm -rf -- "${STAGED_STATIC}"
  fi
  if [[ -n "${WORKDIR}" && -d "${WORKDIR}" ]]; then
    rm -rf -- "${WORKDIR}"
  fi
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || die "Required command not found: $1"
}

release_asset_field() {
  local json_file="$1"
  local asset_name="$2"
  local field="$3"
  if command -v python3 >/dev/null 2>&1; then
    python3 - "${json_file}" "${asset_name}" "${field}" <<'PY'
import json
import sys

path, asset_name, field = sys.argv[1], sys.argv[2], sys.argv[3]
with open(path, encoding="utf-8") as handle:
    data = json.load(handle)
for asset in data.get("assets", []):
    name = asset.get("name", "")
    if asset_name == "ARCHIVE":
        matched = name.startswith("kinworth-") and name.endswith("-linux-arm64.tar.gz")
    else:
        matched = name == asset_name
    if matched:
        value = asset.get(field, "")
        if value:
            print(value)
            raise SystemExit(0)
raise SystemExit("release asset not found")
PY
  elif command -v jq >/dev/null 2>&1; then
    if [[ "${asset_name}" == "ARCHIVE" ]]; then
      jq -r --arg field "${field}" \
        '[.assets[] | select(.name | test("^kinworth-.*-linux-arm64\\.tar\\.gz$")) | .[$field]][0] // empty' \
        "${json_file}"
    else
      jq -r --arg name "${asset_name}" --arg field "${field}" \
        '[.assets[] | select(.name == $name) | .[$field]][0] // empty' \
        "${json_file}"
    fi
  else
    die "Need python3 or jq to parse the GitHub Releases API response"
  fi
}

normalize_tag() {
  local raw="$1"
  if [[ "${raw}" == "latest" ]]; then
    printf '%s\n' "latest"
    return
  fi
  if [[ "${raw}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]; then
    printf '%s\n' "${raw}"
    return
  fi
  if [[ "${raw}" =~ ^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.-]+)?$ ]]; then
    printf 'v%s\n' "${raw}"
    return
  fi
  die "Tag must be latest or look like v0.1.0, got: ${raw}"
}

gh_authenticated() {
  command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1
}

# curl with the token when one is set. A public repository needs none.
github_curl() {
  local version=(-H "X-GitHub-Api-Version: 2022-11-28")
  if [[ -n "${GITHUB_TOKEN:-}" ]]; then
    # Every user of the machine can read the arguments of a command, so the token
    # goes through a file descriptor. printf is part of bash and starts no process.
    curl -H @<(printf 'Authorization: Bearer %s\n' "${GITHUB_TOKEN}") "${version[@]}" "$@"
  else
    curl "${version[@]}" "$@"
  fi
}

api_get() {
  local url="$1"
  local dest="$2"
  github_curl -fsSL \
    -H "Accept: application/vnd.github+json" \
    -o "${dest}" \
    "${url}"
}

download_asset_curl() {
  local asset_url="$1"
  local dest="$2"
  local headers status location
  headers="$(mktemp "${WORKDIR}/headers.XXXXXX")"
  status="$(
    github_curl -sS -D "${headers}" -o /dev/null -w '%{http_code}' \
      -H "Accept: application/octet-stream" \
      "${asset_url}"
  )"
  if [[ "${status}" == "200" ]]; then
    github_curl -fsSL \
      -H "Accept: application/octet-stream" \
      -o "${dest}" \
      "${asset_url}"
    return
  fi
  if [[ "${status}" == "302" || "${status}" == "301" || "${status}" == "307" ]]; then
    location="$(awk 'tolower($1) == "location:" {sub(/\r$/, "", $2); print $2; exit}' "${headers}")"
    [[ -n "${location}" ]] || die "GitHub asset download did not return a Location header"
    curl -fsSL -o "${dest}" "${location}"
    return
  fi
  die "GitHub asset download failed with HTTP ${status}"
}

download_with_gh() {
  local tag="$1"
  local dest="$2"
  if [[ "${tag}" == "latest" ]]; then
    gh release download --repo "${REPO}" --dir "${dest}" \
      --pattern 'kinworth-*-linux-arm64.tar.gz' \
      --pattern 'SHA256SUMS.txt'
  else
    gh release download "${tag}" --repo "${REPO}" --dir "${dest}" \
      --pattern 'kinworth-*-linux-arm64.tar.gz' \
      --pattern 'SHA256SUMS.txt'
  fi
}

download_with_curl() {
  local tag="$1"
  local dest="$2"
  local release_json archive_name archive_url sums_url
  release_json="${dest}/release.json"
  if [[ "${tag}" == "latest" ]]; then
    api_get "https://api.github.com/repos/${REPO}/releases/latest" "${release_json}"
  else
    api_get "https://api.github.com/repos/${REPO}/releases/tags/${tag}" "${release_json}"
  fi

  archive_name="$(release_asset_field "${release_json}" "ARCHIVE" "name")"
  archive_url="$(release_asset_field "${release_json}" "ARCHIVE" "url")"
  sums_url="$(release_asset_field "${release_json}" "SHA256SUMS.txt" "url")"
  [[ -n "${archive_name}" && -n "${archive_url}" && -n "${sums_url}" ]] \
    || die "Release is missing the ARM64 tarball or SHA256SUMS.txt"

  download_asset_curl "${archive_url}" "${dest}/${archive_name}"
  download_asset_curl "${sums_url}" "${dest}/SHA256SUMS.txt"
}

find_release_root() {
  local extract_dir="$1"
  if [[ -x "${extract_dir}/bin/kinworth-server" ]]; then
    printf '%s\n' "${extract_dir}"
    return
  fi
  local candidate
  shopt -s nullglob
  for candidate in "${extract_dir}"/*; do
    if [[ -x "${candidate}/bin/kinworth-server" ]]; then
      shopt -u nullglob
      printf '%s\n' "${candidate}"
      return
    fi
  done
  shopt -u nullglob
  die "Extracted archive is missing bin/kinworth-server"
}

# The service user owns the data directory and could plant links in it, so root
# must not write there. The script comes in on stdin because only root can read
# the working directory.
backup_ledger() {
  local backup_script="$1"
  if [[ ! -f "${DB_PATH}" ]]; then
    log "No existing ledger at ${DB_PATH}; skipping backup."
    return
  fi
  log "Backing up the ledger at ${DB_PATH}"
  (cd / && runuser -u "${SERVICE_USER}" -- env \
    KINWORTH_DB_PATH="${DB_PATH}" KINWORTH_BACKUP_DIR="${BACKUP_DIR}" \
    bash -s) < "${backup_script}"
}

install_unit() {
  local packaged_unit="$1"
  local changed=0
  if [[ ! -f "${UNIT_PATH}" ]] || ! cmp -s "${packaged_unit}" "${UNIT_PATH}"; then
    install -m 0644 "${packaged_unit}" "${UNIT_PATH}"
    changed=1
  fi
  if [[ "${changed}" -eq 1 ]]; then
    log "Reloading systemd after unit update"
    systemctl daemon-reload
  fi
}

# Value of a setting from the settings file, or the default of the service.
configured() {
  local name="$1" default="$2" value=""
  if [[ -f "${ENV_PATH}" ]]; then
    value="$(sed -n "s/^[[:space:]]*${name}=//p" "${ENV_PATH}" | tail -n 1 | tr -d "\"'\r" | sed 's/^[[:space:]]*//; s/[[:space:]]*$//')"
  fi
  printf '%s\n' "${value:-${default}}"
}

configured_bind() {
  configured KINWORTH_BIND 0.0.0.0:8080
}

wait_for_health() {
  local attempt=1 bind
  bind="$(configured_bind)"
  while (( attempt <= 30 )); do
    # Something else could answer on that port while the service keeps failing.
    if systemctl is-active --quiet "${SERVICE_NAME}" && "${BIN_PATH}" --healthcheck --bind "${bind}"; then
      log "Health check passed: ${bind}"
      return 0
    fi
    sleep 1
    attempt=$((attempt + 1))
  done
  printf 'Health check failed: %s\n' "${bind}" >&2
  systemctl --no-pager --full status "${SERVICE_NAME}" >&2 || true
  journalctl -u "${SERVICE_NAME}" -n 50 --no-pager >&2 || true
  return 1
}

main() {
  local requested tag archive release_root packaged_backup
  if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
    usage
    exit 0
  fi
  if [[ $# -gt 1 ]]; then
    usage >&2
    exit 1
  fi

  DB_PATH="$(configured KINWORTH_DB_PATH "${DB_PATH}")"
  requested="${1:-latest}"
  tag="$(normalize_tag "${requested}")"

  [[ "$(id -u)" -eq 0 ]] || die "Run this script as root (sudo)."
  case "$(uname -m)" in
    aarch64 | arm64) ;;
    *) die "This installer supports ARM64 only (got $(uname -m))" ;;
  esac

  [[ -n "${REPO}" ]] || die "Set GITHUB_REPOSITORY to owner/name"

  need_cmd curl
  need_cmd tar
  need_cmd sha256sum
  need_cmd systemctl
  need_cmd install
  need_cmd cmp
  need_cmd awk
  need_cmd grep
  need_cmd find
  need_cmd runuser

  trap cleanup EXIT
  WORKDIR="$(mktemp -d /tmp/kinworth-install.XXXXXX)"

  log "Installing Kinworth (${tag}) from ${REPO}"
  if gh_authenticated; then
    log "Downloading release assets with gh"
    download_with_gh "${tag}" "${WORKDIR}"
  else
    log "Downloading release assets with curl"
    download_with_curl "${tag}" "${WORKDIR}"
  fi

  shopt -s nullglob
  local archives=("${WORKDIR}"/kinworth-*-linux-arm64.tar.gz)
  shopt -u nullglob
  [[ ${#archives[@]} -eq 1 ]] || die "Download did not produce exactly one ARM64 tarball"
  archive="${archives[0]}"
  [[ -f "${WORKDIR}/SHA256SUMS.txt" ]] \
    || die "Download did not produce SHA256SUMS.txt"

  log "Verifying SHA256SUMS.txt"
  (cd "${WORKDIR}" && sha256sum -c SHA256SUMS.txt)

  mkdir -p "${WORKDIR}/extract"
  tar -xzf "${archive}" -C "${WORKDIR}/extract"
  release_root="$(find_release_root "${WORKDIR}/extract")"
  [[ -f "${release_root}/web/index.html" ]] || die "Extracted archive is missing web/index.html"
  [[ -f "${release_root}/deploy/kinworth.service" ]] \
    || die "Extracted archive is missing deploy/kinworth.service"
  [[ -f "${release_root}/deploy/backup-sqlite.sh" ]] \
    || die "Extracted archive is missing deploy/backup-sqlite.sh"

  if ! getent passwd "${SERVICE_USER}" >/dev/null; then
    log "Creating system user ${SERVICE_USER}"
    useradd --system --home "${DATA_DIR}" --shell /usr/sbin/nologin "${SERVICE_USER}"
  fi

  mkdir -p "${DATA_DIR}" "${OPT_DIR}" "${BACKUP_DIR}"
  chown -hR "${SERVICE_USER}:${SERVICE_GROUP}" "${DATA_DIR}"

  packaged_backup="${release_root}/deploy/backup-sqlite.sh"
  backup_ledger "${packaged_backup}"

  log "Installing binary and dashboard"
  STAGED_BIN="${BIN_PATH}.new"
  install -m 0755 "${release_root}/bin/kinworth-server" "${STAGED_BIN}"
  mv -f "${STAGED_BIN}" "${BIN_PATH}"
  STAGED_BIN=""

  STAGED_STATIC="${STATIC_DIR}.new"
  rm -rf -- "${STAGED_STATIC}"
  mkdir -p "${STAGED_STATIC}"
  cp -R "${release_root}/web/." "${STAGED_STATIC}/"
  find "${STAGED_STATIC}" -type d -exec chmod 0755 {} +
  find "${STAGED_STATIC}" -type f -exec chmod 0644 {} +
  if [[ -d "${STATIC_DIR}" ]]; then
    rm -rf -- "${STATIC_DIR}.old"
    mv "${STATIC_DIR}" "${STATIC_DIR}.old"
  fi
  mv "${STAGED_STATIC}" "${STATIC_DIR}"
  STAGED_STATIC=""
  rm -rf -- "${STATIC_DIR}.old"

  install -m 0755 "${packaged_backup}" "${OPT_DIR}/backup-sqlite.sh"
  if [[ -f "${release_root}/deploy/install-release.sh" ]]; then
    install -m 0755 "${release_root}/deploy/install-release.sh" "${OPT_DIR}/install-release.sh"
    printf '%s\n' "${REPO}" > "${OPT_DIR}/repository"
  fi

  install_unit "${release_root}/deploy/kinworth.service"

  log "Restarting ${SERVICE_NAME}"
  systemctl enable "${SERVICE_NAME}" >/dev/null
  systemctl restart "${SERVICE_NAME}"
  wait_for_health
  log "Kinworth ${tag} is running on $(configured_bind). Your own settings belong in ${ENV_PATH}."
  log "Unlock it once in the browser; the ledger stays closed after every restart."
}

main "$@"
