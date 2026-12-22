#!/usr/bin/env sh
set -eu

# XDG user-space installer / updater / uninstaller for wfm-desktop (Linux x86_64).

APP_NAME="wfm-desktop"
DESKTOP_ID="warframe-market-trends"
ICON_NAME="warframe-market-trends"
APP_IDENTIFIER="com.alasdiel.warframe-market-trends"
ARCHIVE_NAME="wfm-desktop-linux-x86_64.tar.gz"
SHA_NAME="${ARCHIVE_NAME}.sha256"

WFM_INSTALL_REPO="${WFM_INSTALL_REPO:-alasdiel/warframe-market-rates}"
WFM_GITHUB_API_URL="${WFM_GITHUB_API_URL:-https://api.github.com}"
WFM_GITHUB_URL="${WFM_GITHUB_URL:-https://github.com}"

TMP_DIR=""
BIN_STAGE=""
UNINSTALL_STAGE=""
ICON_STAGE=""
DESKTOP_STAGE=""

log() {
  printf '%s\n' "$*"
}

warn() {
  printf 'Warning: %s\n' "$*" >&2
}

die() {
  printf 'Error: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: install.sh [OPTIONS]

Install, update, or uninstall wfm-desktop in XDG user-space (~/.local).

Options:
  (no flags)           Install or update to the latest GitHub Release
  --update             Update to the latest release (or --version tag)
  --version vX.Y.Z     Install or update to a specific release tag
  --version=vX.Y.Z     Same as --version vX.Y.Z
  --uninstall          Remove binary, desktop entry, icon, and uninstall helper
                       (preserves market.db user data)
  --purge              With --uninstall, also remove user data directory
  -h, --help           Show this help message and exit

Environment overrides:
  HOME, XDG_BIN_HOME, XDG_DATA_HOME
  WFM_INSTALL_REPO     (default: alasdiel/warframe-market-rates)
  WFM_GITHUB_API_URL   (default: https://api.github.com)
  WFM_GITHUB_URL       (default: https://github.com)
EOF
}

cleanup() {
  if [ -n "${TMP_DIR:-}" ] && [ -d "$TMP_DIR" ]; then
    rm -rf "$TMP_DIR"
  fi
  if [ -n "${BIN_STAGE:-}" ]; then
    rm -f "$BIN_STAGE"
  fi
  if [ -n "${UNINSTALL_STAGE:-}" ]; then
    rm -f "$UNINSTALL_STAGE"
  fi
  if [ -n "${ICON_STAGE:-}" ]; then
    rm -f "$ICON_STAGE"
  fi
  if [ -n "${DESKTOP_STAGE:-}" ]; then
    rm -f "$DESKTOP_STAGE"
  fi
}

trap cleanup EXIT
trap 'trap - EXIT; cleanup; exit 130' INT
trap 'trap - EXIT; cleanup; exit 143' TERM

validate_tag_token() {
  token="$1"
  if ! printf '%s\n' "$token" | awk 'NR > 1 { exit 1 } /^$/ { exit 1 } /^-/ { exit 1 } /[[:space:]\/]/ { exit 1 }'; then
    return 1
  fi
  return 0
}

normalize_tag() {
  case "$1" in
    v*) printf '%s\n' "$1" ;;
    *) printf 'v%s\n' "$1" ;;
  esac
}

strip_v() {
  printf '%s\n' "${1#v}"
}

refresh_desktop_caches() {
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPLICATIONS_DIR" >/dev/null 2>&1 || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
  fi
}

require_cmd() {
  if ! command -v "$1" >/dev/null 2>&1; then
    die "Required tool not found: $1"
  fi
}

check_platform_and_tools() {
  os_name="$(uname -s)"
  arch_name="$(uname -m)"

  if [ "$os_name" != "Linux" ]; then
    die "Unsupported OS: $os_name (only Linux is supported)"
  fi

  case "$arch_name" in
    x86_64|amd64) ;;
    *) die "Unsupported architecture: $arch_name (only x86_64/amd64 is supported)" ;;
  esac

  require_cmd curl
  require_cmd tar
  require_cmd awk
  require_cmd sed
  require_cmd grep
  require_cmd tr
  require_cmd mktemp

  if ! command -v sha256sum >/dev/null 2>&1 && ! command -v shasum >/dev/null 2>&1; then
    die "Required tool not found: sha256sum (or shasum)"
  fi
}

compute_sha256() {
  file_path="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file_path" | awk '{print $1}' | tr 'A-F' 'a-f'
  else
    shasum -a 256 "$file_path" | awk '{print $1}' | tr 'A-F' 'a-f'
  fi
}

fetch_latest_tag() {
  api_url="${WFM_GITHUB_API_URL%/}/repos/${WFM_INSTALL_REPO}/releases/latest"
  release_json="$(curl -fsSL -H 'Accept: application/vnd.github+json' "$api_url")" || die "Failed to query latest release from $api_url"

  tag="$(printf '%s' "$release_json" \
    | tr '{,}' '\n\n\n' \
    | sed -n 's/^[[:space:]]*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
    | sed -n '1p')"

  if [ -z "$tag" ]; then
    die "Could not parse tag_name from release metadata at $api_url"
  fi
  if ! validate_tag_token "$tag"; then
    die "Invalid release tag_name received: $tag"
  fi

  printf '%s\n' "$tag"
}

write_uninstall_helper() {
  target_path="$1"
  cat >"$target_path" <<'EOF'
#!/usr/bin/env sh
set -eu

usage() {
  cat <<'USAGE'
Usage: wfm-desktop-uninstall [--purge] [--help]

Remove wfm-desktop binary, desktop entry, icon, and this uninstall helper.
User database in $XDG_DATA_HOME/com.alasdiel.warframe-market-trends is preserved
unless --purge is passed.

Options:
  --purge     Also remove user database and application data directory
  -h, --help  Show this help message and exit
USAGE
}

purge=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --purge)
      purge=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      printf 'Error: Unknown option: %s\n' "$1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

HOME_DIR="${HOME:?HOME must be set}"
BIN_DIR="${XDG_BIN_HOME:-$HOME_DIR/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME_DIR/.local/share}"
APPLICATIONS_DIR="$DATA_HOME/applications"
ICONS_DIR="$DATA_HOME/icons/hicolor/128x128/apps"
APP_DATA_DIR="$DATA_HOME/com.alasdiel.warframe-market-trends"

rm -f \
  "$BIN_DIR/wfm-desktop" \
  "$BIN_DIR/wfm-desktop-uninstall" \
  "$APPLICATIONS_DIR/warframe-market-trends.desktop" \
  "$ICONS_DIR/warframe-market-trends.png"

if [ "$purge" -eq 1 ]; then
  rm -rf "$APP_DATA_DIR"
  printf 'Removed wfm-desktop and purged user data directory: %s\n' "$APP_DATA_DIR"
else
  printf 'Removed wfm-desktop. Preserved user data directory: %s\n' "$APP_DATA_DIR"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "$APPLICATIONS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "$DATA_HOME/icons/hicolor" >/dev/null 2>&1 || true
fi
EOF
}

format_desktop_exec() {
  WFM_EXEC_BIN="$1" awk '
BEGIN {
  s = ENVIRON["WFM_EXEC_BIN"]
  if (s != "" && s !~ /[[:space:]"'\''\\><~|&;$*?#()`%=]/) {
    printf "%s\n", s
  } else {
    out = ""
    n = length(s)
    for (i = 1; i <= n; i++) {
      c = substr(s, i, 1)
      if (c == "\\") {
        out = out "\\\\\\\\"
      } else if (c == "\"" || c == "$" || c == "`") {
        out = out "\\\\" c
      } else if (c == "%") {
        out = out "%%"
      } else {
        out = out c
      }
    }
    printf "\"%s\"\n", out
  }
}'
}

write_desktop_entry() {
  target_path="$1"
  exec_bin="$(format_desktop_exec "$2")"
  cat >"$target_path" <<EOF
[Desktop Entry]
Type=Application
Name=Warframe Market Trends
Comment=Platinum trade finder and market analytics for warframe.market
Exec=${exec_bin}
Icon=${ICON_NAME}
Terminal=false
Categories=Utility;Game;
StartupWMClass=${APP_NAME}
EOF
}

do_uninstall() {
  purge_flag="$1"

  rm -f \
    "$BIN_DIR/$APP_NAME" \
    "$BIN_DIR/wfm-desktop-uninstall" \
    "$APPLICATIONS_DIR/$DESKTOP_ID.desktop" \
    "$ICONS_DIR/$ICON_NAME.png"

  if [ "$purge_flag" -eq 1 ]; then
    rm -rf "$APP_DATA_DIR"
    log "Uninstalled wfm-desktop and purged user data: $APP_DATA_DIR"
  else
    log "Uninstalled wfm-desktop. Preserved user data: $APP_DATA_DIR"
  fi

  refresh_desktop_caches
}

do_install_or_update() {
  requested_ver="$1"

  check_platform_and_tools

  if [ -n "$requested_ver" ]; then
    target_tag="$(normalize_tag "$requested_ver")"
  else
    target_tag="$(fetch_latest_tag)"
  fi

  target_ver="$(strip_v "$target_tag")"

  installed_ver=""
  if [ -x "$BIN_DIR/$APP_NAME" ]; then
    if ver_out="$("$BIN_DIR/$APP_NAME" --version 2>/dev/null)"; then
      installed_ver="$(printf '%s\n' "$ver_out" | awk 'NR==1 {print $2}')" || true
      installed_ver="$(strip_v "$installed_ver")"
    fi
  fi

  if [ -n "$installed_ver" ] && [ "$installed_ver" = "$target_ver" ]; then
    log "wfm-desktop $target_ver is already up to date at $BIN_DIR/$APP_NAME"
    exit 0
  fi

  TMP_DIR="$(mktemp -d)"

  base_dl_url="${WFM_GITHUB_URL%/}/${WFM_INSTALL_REPO}/releases/download/${target_tag}"
  archive_url="${base_dl_url}/${ARCHIVE_NAME}"
  sha_url="${base_dl_url}/${SHA_NAME}"
  archive_path="$TMP_DIR/$ARCHIVE_NAME"
  sha_path="$TMP_DIR/$SHA_NAME"

  log "Downloading wfm-desktop ($target_tag)..."
  curl -fsSL -o "$archive_path" "$archive_url" || die "Failed to download archive from $archive_url"
  curl -fsSL -o "$sha_path" "$sha_url" || die "Failed to download checksum from $sha_url"

  expected_sha="$(awk 'NR==1 {print $1}' "$sha_path" | tr 'A-F' 'a-f')"
  if ! printf '%s\n' "$expected_sha" | grep -Eq '^[0-9a-f]{64}$'; then
    die "Invalid SHA-256 digest format in $SHA_NAME"
  fi

  actual_sha="$(compute_sha256 "$archive_path")"
  if [ "$actual_sha" != "$expected_sha" ]; then
    die "SHA-256 checksum verification failed (expected $expected_sha, got $actual_sha)"
  fi
  log "Verified SHA-256 checksum: $actual_sha"

  extract_dir="$TMP_DIR/extract"
  mkdir -p "$extract_dir"
  tar -xzf "$archive_path" -C "$extract_dir" || die "Failed to extract $ARCHIVE_NAME"

  extracted_bin="$extract_dir/$APP_NAME"
  extracted_icon="$extract_dir/$ICON_NAME.png"

  if [ ! -f "$extracted_bin" ] || [ ! -s "$extracted_bin" ]; then
    die "Extracted archive is missing non-empty $APP_NAME binary"
  fi
  if [ ! -f "$extracted_icon" ] || [ ! -s "$extracted_icon" ]; then
    die "Extracted archive is missing non-empty $ICON_NAME.png icon"
  fi

  mkdir -p "$BIN_DIR" "$APPLICATIONS_DIR" "$ICONS_DIR"

  BIN_STAGE="$BIN_DIR/.${APP_NAME}.tmp.$$"
  ICON_STAGE="$ICONS_DIR/.${ICON_NAME}.png.tmp.$$"
  UNINSTALL_STAGE="$BIN_DIR/.wfm-desktop-uninstall.tmp.$$"
  DESKTOP_STAGE="$APPLICATIONS_DIR/.${DESKTOP_ID}.desktop.tmp.$$"

  cp "$extracted_bin" "$BIN_STAGE"
  chmod 0755 "$BIN_STAGE"

  cp "$extracted_icon" "$ICON_STAGE"
  chmod 0644 "$ICON_STAGE"

  write_uninstall_helper "$UNINSTALL_STAGE"
  chmod 0755 "$UNINSTALL_STAGE"

  write_desktop_entry "$DESKTOP_STAGE" "$BIN_DIR/$APP_NAME"
  chmod 0644 "$DESKTOP_STAGE"

  mv -f "$BIN_STAGE" "$BIN_DIR/$APP_NAME"
  BIN_STAGE=""

  mv -f "$ICON_STAGE" "$ICONS_DIR/$ICON_NAME.png"
  ICON_STAGE=""

  mv -f "$UNINSTALL_STAGE" "$BIN_DIR/wfm-desktop-uninstall"
  UNINSTALL_STAGE=""

  mv -f "$DESKTOP_STAGE" "$APPLICATIONS_DIR/$DESKTOP_ID.desktop"
  DESKTOP_STAGE=""

  refresh_desktop_caches

  log "Installed wfm-desktop $target_ver to $BIN_DIR/$APP_NAME"
  log "Desktop entry: $APPLICATIONS_DIR/$DESKTOP_ID.desktop"
  log "Uninstall helper: $BIN_DIR/wfm-desktop-uninstall"

  case ":${PATH:-}:" in
    *":$BIN_DIR:"*) ;;
    *)
      warn "$BIN_DIR is not in your PATH. Add 'export PATH=\"$BIN_DIR:\$PATH\"' to your shell profile."
      ;;
  esac
}

has_update=0
has_uninstall=0
has_purge=0
requested_version=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --update)
      has_update=1
      shift
      ;;
    --version)
      if [ "$#" -lt 2 ]; then
        die "--version requires a value (e.g. --version v0.1.0)"
      fi
      if [ -z "$2" ] || ! validate_tag_token "$2"; then
        die "Invalid version value for --version: '$2'"
      fi
      requested_version="$2"
      shift 2
      ;;
    --version=*)
      ver_val="${1#--version=}"
      if [ -z "$ver_val" ] || ! validate_tag_token "$ver_val"; then
        die "Invalid version value for --version=: '$ver_val'"
      fi
      requested_version="$ver_val"
      shift
      ;;
    --uninstall)
      has_uninstall=1
      shift
      ;;
    --purge)
      has_purge=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "Unknown option: $1 (run with --help for usage)"
      ;;
  esac
done

if [ "$has_purge" -eq 1 ] && [ "$has_uninstall" -eq 0 ]; then
  die "--purge requires --uninstall"
fi

if [ "$has_uninstall" -eq 1 ] && { [ "$has_update" -eq 1 ] || [ -n "$requested_version" ]; }; then
  die "Conflicting flags: --uninstall cannot be combined with --update or --version"
fi

HOME_DIR="${HOME:?HOME must be set}"
BIN_DIR="${XDG_BIN_HOME:-$HOME_DIR/.local/bin}"
DATA_HOME="${XDG_DATA_HOME:-$HOME_DIR/.local/share}"
APPLICATIONS_DIR="$DATA_HOME/applications"
ICONS_DIR="$DATA_HOME/icons/hicolor/128x128/apps"
APP_DATA_DIR="$DATA_HOME/$APP_IDENTIFIER"

if [ "$has_uninstall" -eq 1 ]; then
  do_uninstall "$has_purge"
else
  do_install_or_update "$requested_version"
fi
