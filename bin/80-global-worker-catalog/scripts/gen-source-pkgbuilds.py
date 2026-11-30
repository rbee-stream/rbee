"""Write the worker catalog's from-source PKGBUILDs (one per worker and backend).

Run from bin/80-global-worker-catalog: python3 scripts/gen-source-pkgbuilds.py public/pkgbuilds/source
"""
import sys
from pathlib import Path

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)

WORKERS = [
    # crate, binary prefix
    ("llm-worker-rbee", "llm-worker-rbee"),
    ("sd-worker-rbee", "sd-worker"),
]
BACKENDS = {
    "cpu": ("'x86_64' 'aarch64'", "CPU", ""),
    "cuda": ("'x86_64'", "NVIDIA GPUs (CUDA)", ", plus the CUDA toolkit (nvcc)"),
    "metal": ("'aarch64'", "Apple Silicon (Metal)", ""),
    "rocm": ("'x86_64'", "AMD GPUs (ROCm)", ", plus ROCm"),
}

CUDA_ENV = """
    # A service's PATH often lacks the CUDA toolkit.
    if ! command -v nvcc >/dev/null 2>&1 && [ -x /usr/local/cuda/bin/nvcc ]; then
        export PATH="$PATH:/usr/local/cuda/bin"
    fi
    # cudarc 0.17 only recognises CUDA up to 13.0; tell it 13.0 for any CUDA 13.
    if [ -z "${CUDARC_CUDA_VERSION:-}" ] && command -v nvcc >/dev/null 2>&1; then
        if nvcc --version | grep -q "release 13\\."; then
            export CUDARC_CUDA_VERSION=13000
        fi
    fi
"""

TEMPLATE = """# {crate} for {desc}, built from source by rbee-hive.
# build() clones the latest rbee stream release tag (or RBEE_WORKER_REF, e.g. a branch) into
# ~/.cache/rbee/worker-build and builds there, so the build doesn't fill /tmp and later
# builds reuse it. Needs git, Rust (https://rustup.rs) and a C compiler{extra}.

pkgname={crate}-{backend}-git
pkgver=0.1.0
pkgrel=1
pkgdesc="rbee stream {crate} for {desc} (built from source)"
arch=({arches})
url="https://github.com/rbee-stream/rbee"
license=('GPL-3.0-or-later')
# build() clones the repository itself. rbee-hive 0.1.0 refuses an empty source list and
# skips entries it doesn't recognise, so this placeholder keeps that hive working.
source=("cloned-by-build")

build() {{
    export PATH="$HOME/.cargo/bin:$PATH"
    for tool in git cargo; do
        if ! command -v "$tool" >/dev/null 2>&1; then
            echo "Building from source needs $tool. Rust: https://rustup.rs" >&2
            exit 1
        fi
    done

    repo_url="https://github.com/rbee-stream/rbee.git"
    ref="${{RBEE_WORKER_REF:-}}"
    if [ -z "$ref" ]; then
        ref="$(git ls-remote --tags --refs "$repo_url" 'v*' | sed 's#.*refs/tags/##' | sort -V | tail -1)"
    fi
    [ -n "$ref" ] || {{ echo "Could not find a release tag" >&2; exit 1; }}

    cache="${{XDG_CACHE_HOME:-$HOME/.cache}}/rbee/worker-build"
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
    elif [ -n "${{RBEE_WORKER_REF:-}}" ]; then
        git -C "$repo" pull --ff-only
    fi
    # The Rust dependency forks; their submodule URLs are SSH, which needs a GitHub key.
    git -C "$repo" -c url."https://github.com/".insteadOf="git@github.com:" \\
        submodule update --init --depth 1 deps/candle deps/rocm-rs deps/ug
{cuda_env}
    export CARGO_TARGET_DIR="$cache/target"
    cargo build --release --locked --manifest-path "$repo/Cargo.toml" \\
        -p {crate} --no-default-features --features {backend} --bin {binary}

    mkdir -p "$srcdir"
    cp "$CARGO_TARGET_DIR/release/{binary}" "$srcdir/{binary}"
}}

package() {{
    install -Dm755 "$srcdir/{binary}" "$pkgdir/usr/local/bin/{binary}"
}}
"""

for crate, prefix in WORKERS:
    for backend, (arches, desc, extra) in BACKENDS.items():
        text = TEMPLATE.format(
            crate=crate,
            backend=backend,
            binary=f"{prefix}-{backend}",
            arches=arches,
            desc=desc,
            extra=extra,
            cuda_env=CUDA_ENV if backend == "cuda" else "",
        )
        path = out / f"{crate}-{backend}.PKGBUILD"
        path.write_text(text)
        print(path)
