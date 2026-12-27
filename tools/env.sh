ROOT="$(cd "$(dirname "${BASH_SOURCE:-$0}")/.." && pwd)"
export OC_WP="$1"
f="$ROOT/.cache/rustup-home"
if ! [ -s "$f" ] || ! [ -d "$(cat "$f")" ]; then
  if ! command -v rustup >/dev/null; then
    echo "env.sh: rustup is missing. Install Rust with rustup (https://rustup.rs), open a new shell and try again." >&2
    return 1
  fi
  mkdir -p "$ROOT/.cache" && rustup show home > "$f" || return 1
fi
export RUSTUP_HOME="$(cat "$f")"                              # the installed compiler, noted before HOME changes
export HOME="$ROOT/.cache/home" CFFIXED_USER_HOME="$ROOT/.cache/home"
export CARGO_HOME="$ROOT/.cache/cargo" CARGO_TARGET_DIR="$ROOT/.build/cargo/$OC_WP" CARGO_BUILD_JOBS=3
export CARGO_INCREMENTAL=0                                       # saves about 1 GB for each build folder
export TMPDIR="$ROOT/.cache/tmp/$OC_WP/" CLANG_MODULE_CACHE_PATH="$ROOT/.cache/swift/modules"
export SWIFTPM_MODULECACHE_OVERRIDE="$CLANG_MODULE_CACHE_PATH"
# The oldest macOS everything is built for, and the SDK it is built with. tools/macos_check.py compares the results with them.
export MACOSX_DEPLOYMENT_TARGET="$(sed -n 's/^minimum_macos *= *"\(.*\)".*/\1/p' "$ROOT/brand.toml")" OC_MACOS_SDK=27.2
# What Rust does anyway. Named here, it makes Cargo build everything again when the oldest macOS changes.
export RUSTFLAGS="-Clink-arg=-mmacosx-version-min=$MACOSX_DEPLOYMENT_TARGET"
export OC_RUST_LIB_DIR="$ROOT/.build/shared/debug" OPENCROSS_HOME="$ROOT/.run/$OC_WP"
# The engine for this Mac, or for the one that $OPENCROSS_TEST_MAC describes.
export OC_ENGINE="$ROOT/.engine/$(/usr/bin/python3 "$ROOT/tools/engines.py" version)" OC_LLVM_MINGW="$ROOT/.tools/llvm-mingw"
mkdir -p "$HOME" "$TMPDIR" "$OPENCROSS_HOME" "$CLANG_MODULE_CACHE_PATH"
