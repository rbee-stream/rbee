# llm-worker-rbee for Apple Silicon (Metal), built from source by rbee-hive.
# build() clones the latest rbee stream release tag (or RBEE_WORKER_REF, e.g. a branch) into
# ~/.cache/rbee/worker-build and builds there, so the build doesn't fill /tmp and later
# builds reuse it. Needs git, Rust (https://rustup.rs) and a C compiler.

pkgname=llm-worker-rbee-metal-git
pkgver=0.1.0
pkgrel=1
pkgdesc="rbee stream llm-worker-rbee for Apple Silicon (Metal) (built from source)"
arch=('aarch64')
url="https://github.com/rbee-stream/rbee"
license=('GPL-3.0-or-later')
# build() clones the repository itself. rbee-hive 0.1.0 refuses an empty source list and
# skips entries it doesn't recognise, so this placeholder keeps that hive working.
source=("cloned-by-build")

build() {
    export PATH="$HOME/.cargo/bin:$PATH"
    for tool in git cargo; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "Building from source needs $tool. Rust: https://rustup.rs" >&2
            exit 1
        fi
    done

    repo_url="https://github.com/rbee-stream/rbee.git"
    ref="${RBEE_WORKER_REF:-}"
    if [ -z "$ref" ]; then
        ref="$(git ls-remote --tags --refs "$repo_url" 'v*' | sed 's#.*refs/tags/##' | sort -V | tail -1)"
    fi
    [ -n "$ref" ] || { echo "Could not find a release tag" >&2; exit 1; }

    cache="${XDG_CACHE_HOME:-$HOME/.cache}/rbee/worker-build"
    repo="$cache/src-$ref"
    if [ -e "$repo" ] && [ ! -d "$repo/.git" ]; then
        echo "$repo is not a git checkout; delete it and try again" >&2
        exit 1
    fi
    if [ ! -d "$repo" ]; then
        echo "Cloning rbee stream $ref"
        mkdir -p "$cache"
        partial="$repo.partial-$$"
        git clone --depth 1 --branch "$ref" "$repo_url" "$partial"
        mv "$partial" "$repo"
    elif [ -n "${RBEE_WORKER_REF:-}" ]; then
        git -C "$repo" pull --ff-only
    fi
    # The Rust dependency forks; their submodule URLs are SSH, which needs a GitHub key.
    git -C "$repo" -c url."https://github.com/".insteadOf="git@github.com:" \
        submodule update --init --depth 1 deps/candle deps/rocm-rs deps/ug

    export CARGO_TARGET_DIR="$cache/target"
    cargo build --release --locked --manifest-path "$repo/Cargo.toml" \
        -p llm-worker-rbee --no-default-features --features metal --bin llm-worker-rbee-metal

    mkdir -p "$srcdir"
    cp "$CARGO_TARGET_DIR/release/llm-worker-rbee-metal" "$srcdir/llm-worker-rbee-metal"
}

package() {
    install -Dm755 "$srcdir/llm-worker-rbee-metal" "$pkgdir/usr/local/bin/llm-worker-rbee-metal"
}
