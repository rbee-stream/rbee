#!/bin/sh
# rbee stream installer: downloads the latest release from GitHub and installs
# its programs: the command line rbee, the queen queen-rbee and the hive rbee-hive.
#
#   curl -fsSL https://rbee.stream/install | sh
#
# Settings (environment variables):
#   VERSION      release to install, e.g. 0.2.0 (default: latest)
#   INSTALL_DIR  where the binaries go (default: ~/.local/bin)
#   RBEE_RELEASE_URL  download from here instead of GitHub (a mirror, or for testing)
#
# POSIX sh on purpose: `curl … | sh` runs dash on Debian and Ubuntu.
set -eu

REPO="rbee-stream/rbee"
VERSION="${VERSION:-latest}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/.local/bin}"
BINARIES="rbee queen-rbee rbee-hive"

say() { printf '%s\n' "$*"; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

command -v curl >/dev/null 2>&1 || fail "curl is required"
command -v tar >/dev/null 2>&1 || fail "tar is required"

case "$(uname -s)" in
  Linux) PLATFORM=linux ;;
  Darwin) PLATFORM=macos ;;
  *) fail "unsupported OS: $(uname -s). rbee stream supports Linux and macOS (on Windows, use WSL 2)." ;;
esac

case "$(uname -m)" in
  x86_64 | amd64) ARCH=x86_64 ;;
  aarch64 | arm64) ARCH=aarch64 ;;
  *) fail "unsupported CPU architecture: $(uname -m)" ;;
esac

if [ -n "${RBEE_RELEASE_URL:-}" ]; then
  BASE="$RBEE_RELEASE_URL"
elif [ "$VERSION" = "latest" ]; then
  BASE="https://github.com/$REPO/releases/latest/download"
else
  BASE="https://github.com/$REPO/releases/download/v${VERSION#v}"
fi

TARBALL="rbee-$PLATFORM-$ARCH.tar.gz"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT INT TERM

say "Downloading rbee stream ($VERSION) for $PLATFORM-$ARCH…"
curl -fsSL "$BASE/$TARBALL" -o "$TMP/$TARBALL" ||
  fail "download failed: $BASE/$TARBALL
  Releases: https://github.com/$REPO/releases"

# Verify the download against the release's checksums. Without them nothing is installed.
curl -fsSL "$BASE/SHA256SUMS" -o "$TMP/SHA256SUMS" ||
  fail "could not download the checksums: $BASE/SHA256SUMS"
expected="$(grep " $TARBALL\$" "$TMP/SHA256SUMS" | cut -d' ' -f1)"
[ -n "$expected" ] || fail "SHA256SUMS does not list $TARBALL"
if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$TMP/$TARBALL" | cut -d' ' -f1)"
else
  actual="$(shasum -a 256 "$TMP/$TARBALL" | cut -d' ' -f1)"
fi
[ "$expected" = "$actual" ] || fail "checksum mismatch for $TARBALL"

tar -xzf "$TMP/$TARBALL" -C "$TMP"
mkdir -p "$INSTALL_DIR"
for bin in $BINARIES; do
  [ -f "$TMP/$bin" ] || fail "$bin is missing from $TARBALL"
  install -m 755 "$TMP/$bin" "$INSTALL_DIR/$bin"
  say "  installed $INSTALL_DIR/$bin"
done

version="$("$INSTALL_DIR/rbee" --version)" || fail "$INSTALL_DIR/rbee does not run on this machine"

say ""
say "rbee stream ${version##* } is installed."

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    say ""
    say "$INSTALL_DIR is not on your PATH. Add it, for example:"
    say "  echo 'export PATH=\"$INSTALL_DIR:\$PATH\"' >> ~/.profile"
    ;;
esac

say ""
say "Next steps:"
say "  rbee hive start      # runs models on this machine (port 7835)"
say "  rbee queen start     # has the OpenAI-compatible API (port 7833)"
say "  rbee --help          # all commands"
say ""
say "Guide: https://docs.rbee.stream/first-model"
