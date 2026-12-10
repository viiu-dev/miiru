#!/usr/bin/env sh
# Portable, distro-agnostic build, install, update, and uninstall script for Miiru.
# Relies strictly on standard freedesktop.org / XDG Base Directory specifications.

set -eu

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
REPO_ROOT="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"

XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
BIN_DIR="${MIIRU_BIN_DIR:-$HOME/.local/bin}"

APP_DATA_DIR="$XDG_DATA_HOME/miiru"
ASSETS_DIR="$APP_DATA_DIR/assets"
APPS_DIR="$XDG_DATA_HOME/applications"
ICONS_DIR="$XDG_DATA_HOME/icons/hicolor"
CONFIG_DIR="$XDG_CONFIG_HOME/miiru"
DESKTOP_FILE="$APPS_DIR/miiru.desktop"

ICON_SIZES="16 24 32 48 64 128 256"

MODE="install"
DO_BUILD=1
CARGO_OFFLINE=""
PURGE_DATA=0

usage() {
    cat <<EOF
Usage: $(basename -- "$0") [OPTIONS]

Build and install (or update) Miiru into standard XDG user directories.

Options:
  --no-build      Install/update using existing target/release artifacts
  --offline       Pass --offline to cargo during release build
  --uninstall     Remove installed Miiru binaries, assets, icons, and desktop entry
                  (preserves user database, data, logs, and config)
  --purge-data    With --uninstall, also remove user data and config directories
  -h, --help      Show this help message

Environment overrides:
  XDG_DATA_HOME   Base data directory (default: \$HOME/.local/share)
  XDG_CONFIG_HOME Base config directory (default: \$HOME/.config)
  MIIRU_BIN_DIR   Binary install directory (default: \$HOME/.local/bin)
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --no-build)
            DO_BUILD=0
            ;;
        --offline)
            CARGO_OFFLINE="--offline"
            ;;
        --uninstall)
            MODE="uninstall"
            ;;
        --purge-data)
            PURGE_DATA=1
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'Error: unknown option: %s\n' "$1" >&2
            usage >&2
            exit 1
            ;;
    esac
    shift
done

refresh_caches() {
    if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$APPS_DIR" ]; then
        update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d "$ICONS_DIR" ]; then
        gtk-update-icon-cache -f -t "$ICONS_DIR" >/dev/null 2>&1 || true
    fi
}

install_binary_atomic() {
    src="$1"
    dst="$2"
    tmp="${dst}.tmp.$$"
    cp "$src" "$tmp"
    chmod 0755 "$tmp"
    mv -f "$tmp" "$dst"
}

copy_dir_preserve() {
    src="$1"
    dst="$2"
    if cp -a --reflink=auto "$src" "$dst" 2>/dev/null; then
        return 0
    fi
    cp -a "$src" "$dst"
}

quote_desktop_exec() {
    case "$1" in
        *[[:space:]]*)
            escaped="$(printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g')"
            printf '"%s"' "$escaped"
            ;;
        *)
            printf '%s' "$1"
            ;;
    esac
}

do_uninstall() {
    printf 'Uninstalling Miiru...\n'
    rm -f "$BIN_DIR/miiru" "$BIN_DIR/miiru-server"
    rm -rf "$ASSETS_DIR"
    rm -f "$DESKTOP_FILE"
    rm -f "$ICONS_DIR/scalable/apps/miiru.svg"
    for size in $ICON_SIZES; do
        rm -f "$ICONS_DIR/${size}x${size}/apps/miiru.png"
    done

    if [ "$PURGE_DATA" -eq 1 ]; then
        rm -rf "$APP_DATA_DIR" "$CONFIG_DIR"
        printf 'Removed user data (%s) and config (%s).\n' "$APP_DATA_DIR" "$CONFIG_DIR"
    else
        printf 'Preserved user data in %s and config in %s.\n' "$APP_DATA_DIR" "$CONFIG_DIR"
    fi

    refresh_caches
    printf 'Miiru uninstalled.\n'
}

do_install() {
    if [ "$DO_BUILD" -eq 1 ]; then
        if ! command -v cargo >/dev/null 2>&1; then
            printf 'Error: cargo not found on PATH. Install Rust toolchain first.\n' >&2
            exit 1
        fi
        if command -v rustup >/dev/null 2>&1; then
            if ! rustup target list --installed | grep -qx 'wasm32-unknown-unknown'; then
                printf 'Error: wasm32-unknown-unknown target is not installed.\n' >&2
                printf 'Run: rustup target add wasm32-unknown-unknown\n' >&2
                exit 1
            fi
        fi

        printf 'Building Miiru release (server, WASM frontend, and launcher)...\n'
        # shellcheck disable=SC2086
        cargo build --manifest-path "$REPO_ROOT/Cargo.toml" \
            --release \
            -p miiru-server \
            -p miiru-launcher \
            $CARGO_OFFLINE
    fi

    LAUNCHER_BIN="$REPO_ROOT/target/release/miiru"
    SERVER_BIN="$REPO_ROOT/target/release/miiru-server"
    SRC_ASSETS="$REPO_ROOT/crates/miiru-server/assets"
    SRC_ICONS="$REPO_ROOT/desktop/icons/hicolor"

    for required in \
        "$LAUNCHER_BIN" \
        "$SERVER_BIN" \
        "$SRC_ASSETS/index.html" \
        "$SRC_ASSETS/favicon.svg" \
        "$SRC_ASSETS/style.css" \
        "$SRC_ASSETS/fonts/kana-sans.woff2" \
        "$SRC_ASSETS/fonts/kana-mincho.woff2" \
        "$SRC_ASSETS/fonts/kana-handwritten.woff2" \
        "$SRC_ASSETS/pkg/miiru_client.js" \
        "$SRC_ASSETS/pkg/miiru_client_bg.wasm" \
        "$SRC_ICONS/scalable/apps/miiru.svg"
    do
        if [ ! -f "$required" ]; then
            printf 'Error: expected build artifact missing: %s\n' "$required" >&2
            exit 1
        fi
    done

    mkdir -p "$BIN_DIR" "$APP_DATA_DIR" "$APPS_DIR" "$CONFIG_DIR"

    printf 'Installing binaries into %s...\n' "$BIN_DIR"
    install_binary_atomic "$LAUNCHER_BIN" "$BIN_DIR/miiru"
    install_binary_atomic "$SERVER_BIN" "$BIN_DIR/miiru-server"

    printf 'Installing production web assets into %s...\n' "$ASSETS_DIR"
    STAGE_ASSETS="${ASSETS_DIR}.new.$$"
    OLD_ASSETS="${ASSETS_DIR}.old.$$"
    rm -rf "$STAGE_ASSETS" "$OLD_ASSETS"
    mkdir -p "$STAGE_ASSETS/pkg"
    cp "$SRC_ASSETS/index.html" "$STAGE_ASSETS/index.html"
    cp "$SRC_ASSETS/favicon.svg" "$STAGE_ASSETS/favicon.svg"
    cp "$SRC_ASSETS/style.css" "$STAGE_ASSETS/style.css"
    cp -R "$SRC_ASSETS/fonts" "$STAGE_ASSETS/fonts"
    cp "$SRC_ASSETS/pkg/miiru_client.js" "$STAGE_ASSETS/pkg/miiru_client.js"
    cp "$SRC_ASSETS/pkg/miiru_client_bg.wasm" "$STAGE_ASSETS/pkg/miiru_client_bg.wasm"
    if [ -d "$SRC_ASSETS/pkg/snippets" ]; then
        cp -R "$SRC_ASSETS/pkg/snippets" "$STAGE_ASSETS/pkg/"
    fi
    if [ -f "$SRC_ASSETS/airplane/bridge.js" ]; then
        mkdir -p "$STAGE_ASSETS/airplane"
        cp "$SRC_ASSETS/airplane/bridge.js" "$STAGE_ASSETS/airplane/"
    fi
    if [ -d "$ASSETS_DIR" ]; then
        mv "$ASSETS_DIR" "$OLD_ASSETS"
    fi
    mv "$STAGE_ASSETS" "$ASSETS_DIR"
    rm -rf "$OLD_ASSETS"

    # First-time non-destructive copy of existing repo-root user data (never overwrites).
    if [ ! -e "$APP_DATA_DIR/miiru.db" ] && [ -f "$REPO_ROOT/miiru.db" ]; then
        printf 'Copying existing database to %s/miiru.db (original untouched)...\n' "$APP_DATA_DIR"
        cp -p "$REPO_ROOT/miiru.db" "$APP_DATA_DIR/miiru.db"
        [ -f "$REPO_ROOT/miiru.db-wal" ] && cp -p "$REPO_ROOT/miiru.db-wal" "$APP_DATA_DIR/miiru.db-wal"
        [ -f "$REPO_ROOT/miiru.db-shm" ] && cp -p "$REPO_ROOT/miiru.db-shm" "$APP_DATA_DIR/miiru.db-shm"
    fi
    if [ ! -e "$APP_DATA_DIR/data" ] && [ ! -e "$APP_DATA_DIR/.miiru-data" ] && [ -d "$REPO_ROOT/.miiru-data" ]; then
        printf 'Copying existing runtime data to %s/data (original untouched)...\n' "$APP_DATA_DIR"
        copy_dir_preserve "$REPO_ROOT/.miiru-data" "$APP_DATA_DIR/data"
    fi
    if [ ! -e "$CONFIG_DIR/trackers.json" ] && [ -f "$REPO_ROOT/.miiru-trackers.json" ]; then
        printf 'Copying existing trackers config to %s/trackers.json (original untouched)...\n' "$CONFIG_DIR"
        cp -p "$REPO_ROOT/.miiru-trackers.json" "$CONFIG_DIR/trackers.json"
    fi

    printf 'Installing icons into %s...\n' "$ICONS_DIR"
    mkdir -p "$ICONS_DIR/scalable/apps"
    cp "$SRC_ICONS/scalable/apps/miiru.svg" "$ICONS_DIR/scalable/apps/miiru.svg"
    for size in $ICON_SIZES; do
        src_png="$SRC_ICONS/${size}x${size}/apps/miiru.png"
        if [ -f "$src_png" ]; then
            mkdir -p "$ICONS_DIR/${size}x${size}/apps"
            cp "$src_png" "$ICONS_DIR/${size}x${size}/apps/miiru.png"
        fi
    done

    printf 'Generating desktop entry at %s...\n' "$DESKTOP_FILE"
    EXEC_BIN="$(quote_desktop_exec "$BIN_DIR/miiru")"
    TMP_DESKTOP="${DESKTOP_FILE}.tmp.$$"
    cat > "$TMP_DESKTOP" <<EOF
[Desktop Entry]
Version=1.0
Type=Application
Name=Miiru
GenericName=Language-Learning Media Player
Comment=Local-first media player and Japanese vocabulary mining tool
Exec=$EXEC_BIN
TryExec=$BIN_DIR/miiru
Icon=miiru
Terminal=false
Categories=AudioVideo;Video;Player;
Keywords=anime;japanese;subtitles;yomitan;anki;media;player;mining;
StartupNotify=false
Actions=background;

[Desktop Action background]
Name=Start in Background (Tray Only)
Exec=$EXEC_BIN --no-browser
EOF
    mv -f "$TMP_DESKTOP" "$DESKTOP_FILE"

    if command -v desktop-file-validate >/dev/null 2>&1; then
        desktop-file-validate "$DESKTOP_FILE"
    fi

    refresh_caches

    # Persist installation metadata for the built-in GitHub auto-updater.
    INSTALLED_COMMIT="$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || true)"
    INSTALLED_BRANCH="$(git -C "$REPO_ROOT" rev-parse --abbrev-ref HEAD 2>/dev/null || printf 'main')"
    [ "$INSTALLED_BRANCH" = "HEAD" ] && INSTALLED_BRANCH="main"
    ORIGIN_URL="$(git -C "$REPO_ROOT" remote get-url origin 2>/dev/null || true)"
    REPO_SLUG="$(printf '%s' "$ORIGIN_URL" | sed -E 's#^(https?://github\.com/|git@github\.com:|ssh://git@github\.com/)##; s#\.git$##')"
    [ -z "$REPO_SLUG" ] && REPO_SLUG="viiu-dev/miiru"
    INSTALLED_VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)"
    [ -z "$INSTALLED_VERSION" ] && INSTALLED_VERSION="0.1.0"
    INSTALLED_AT="$(date -u +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || true)"
    ESCAPED_REPO_ROOT="$(printf '%s' "$REPO_ROOT" | sed 's/\\/\\\\/g; s/"/\\"/g')"
    cat > "$APP_DATA_DIR/install-meta.json" <<EOF
{
  "repo_dir": "$ESCAPED_REPO_ROOT",
  "repo_slug": "$REPO_SLUG",
  "branch": "$INSTALLED_BRANCH",
  "installed_commit": "$INSTALLED_COMMIT",
  "installed_version": "$INSTALLED_VERSION",
  "installed_at": "$INSTALLED_AT"
}
EOF

    printf '\nMiiru installed successfully!\n'
    printf '  Launcher:      %s\n' "$BIN_DIR/miiru"
    printf '  Server:        %s\n' "$BIN_DIR/miiru-server"
    printf '  Assets:        %s\n' "$ASSETS_DIR"
    printf '  Data dir:      %s\n' "$APP_DATA_DIR"
    printf '  Config dir:    %s\n' "$CONFIG_DIR"
    printf '  Desktop entry: %s\n' "$DESKTOP_FILE"
}

if [ "$MODE" = "uninstall" ]; then
    do_uninstall
else
    do_install
fi
