#!/bin/sh
# docatlas installer for macOS and Linux.
#   curl -fsSL https://raw.githubusercontent.com/kasaiarashi/docatlas/main/install.sh | sh
# Options (environment variables):
#   DOCATLAS_VERSION      version to install, for example 1.0.0 (default: latest)
#   DOCATLAS_INSTALL_DIR  install directory (default: $HOME/.local/bin)
#   DOCATLAS_TARGET       release target override (default: detected)
set -eu

REPO="kasaiarashi/docatlas"
BIN="docatlas"
INSTALL_DIR="${DOCATLAS_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${DOCATLAS_VERSION:-latest}"

say() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "required tool not found: $1"; }

need curl
need tar
need uname
need mktemp

detect_target() {
  os=$(uname -s)
  arch=$(uname -m)
  case "$os/$arch" in
    Linux/x86_64 | Linux/amd64) echo "x86_64-unknown-linux-musl" ;;
    Darwin/arm64 | Darwin/aarch64) echo "aarch64-apple-darwin" ;;
    Darwin/x86_64) echo "x86_64-apple-darwin" ;;
    *) die "no release binary for $os/$arch. Build from source: cargo install --git https://github.com/$REPO docatlas" ;;
  esac
}

TARGET="${DOCATLAS_TARGET:-$(detect_target)}"

if [ "$VERSION" = "latest" ]; then
  # The /releases/latest redirect avoids the GitHub API rate limit.
  url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "https://github.com/$REPO/releases/latest") \
    || die "cannot reach GitHub"
  TAG="${url##*/}"
else
  TAG="v${VERSION#v}"
fi
case "$TAG" in v[0-9]*) ;; *) die "cannot find a release tag (got '$TAG'). Is there a published release?" ;; esac

ASSET="$BIN-$TAG-$TARGET.tar.gz"
BASE="https://github.com/$REPO/releases/download/$TAG"

TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT INT TERM

say "Installing $BIN $TAG ($TARGET)"
curl -fsSL -o "$TMP/$ASSET" "$BASE/$ASSET" || die "download failed: $BASE/$ASSET"
curl -fsSL -o "$TMP/$ASSET.sha256" "$BASE/$ASSET.sha256" || die "download failed: $BASE/$ASSET.sha256"

want=$(cut -d' ' -f1 "$TMP/$ASSET.sha256" | tr -d '\r' | tr 'A-F' 'a-f')
if command -v sha256sum >/dev/null 2>&1; then
  got=$(sha256sum "$TMP/$ASSET" | cut -d' ' -f1)
elif command -v shasum >/dev/null 2>&1; then
  got=$(shasum -a 256 "$TMP/$ASSET" | cut -d' ' -f1)
else
  die "required tool not found: sha256sum or shasum"
fi
[ "$want" = "$got" ] || die "checksum mismatch: expected $want, got $got. Nothing was installed."

tar -xzf "$TMP/$ASSET" -C "$TMP"
SRC="$TMP/$BIN-$TAG-$TARGET/$BIN"
[ -f "$SRC" ] || die "the archive does not contain $BIN"

mkdir -p "$INSTALL_DIR"
# Write to a temporary name, then rename, so a running copy is replaced safely.
cp "$SRC" "$INSTALL_DIR/.$BIN.new"
chmod 755 "$INSTALL_DIR/.$BIN.new"
mv -f "$INSTALL_DIR/.$BIN.new" "$INSTALL_DIR/$BIN"

say "Installed: $INSTALL_DIR/$BIN"
if "$INSTALL_DIR/$BIN" --version >/dev/null 2>&1; then
  "$INSTALL_DIR/$BIN" --version
else
  say "warning: the installed binary did not run on this machine (target $TARGET)."
fi

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    say ""
    say "$INSTALL_DIR is not on your PATH. Add this line to your shell profile:"
    say "  export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac
say ""
say "Next: run '$BIN init' in a project to register the MCP server."
say "Update later with: $BIN update"
