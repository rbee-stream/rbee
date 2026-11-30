# llm-worker-rbee for Apple Silicon (Metal), from the latest rbee stream GitHub release.
# rbee-hive runs build() and package() when it installs this worker; build() downloads
# llm-worker-rbee-<os>-<arch>-metal.tar.gz and checks it against the release's SHA256SUMS.

pkgname=llm-worker-rbee-metal-bin
pkgver=0.1.1
pkgrel=1
pkgdesc="rbee stream LLM worker for Apple Silicon (Metal) (prebuilt)"
arch=('aarch64')
url="https://github.com/rbee-stream/rbee"
license=('GPL-3.0-or-later')
# build() downloads the tarball itself. rbee-hive 0.1.0 refuses an empty source list and
# skips entries it doesn't recognise, so this placeholder keeps that hive working.
source=("downloaded-by-build")

build() {
    case "$(uname -s)" in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        *) echo "Unsupported OS: $(uname -s)" >&2; exit 1 ;;
    esac
    case "$(uname -m)" in
        x86_64 | amd64) cpu=x86_64 ;;
        aarch64 | arm64) cpu=aarch64 ;;
        *) echo "Unsupported CPU: $(uname -m)" >&2; exit 1 ;;
    esac

    base="https://github.com/rbee-stream/rbee/releases/latest/download"
    tarball="llm-worker-rbee-$os-$cpu-metal.tar.gz"
    mkdir -p "$srcdir"
    cd "$srcdir"
    echo "Downloading $base/$tarball"
    curl -fsSL "$base/$tarball" -o "$tarball"
    curl -fsSL "$base/SHA256SUMS" -o SHA256SUMS
    expected="$(grep " $tarball\$" SHA256SUMS | cut -d' ' -f1)"
    if command -v sha256sum >/dev/null 2>&1; then
        actual="$(sha256sum "$tarball" | cut -d' ' -f1)"
    else
        actual="$(shasum -a 256 "$tarball" | cut -d' ' -f1)"
    fi
    if [ -z "$expected" ] || [ "$expected" != "$actual" ]; then
        echo "Checksum mismatch for $tarball" >&2
        exit 1
    fi
    tar -xzf "$tarball"
}

package() {
    install -Dm755 "$srcdir/llm-worker-rbee-metal" "$pkgdir/usr/local/bin/llm-worker-rbee-metal"
}
