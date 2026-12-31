#!/usr/bin/env bash
# Builds the claricle-wasm npm package.
#
# Usage:
#   claricle-wasm/scripts/build-npm.sh [--target nodejs|web|bundler] \
#       [--out-dir DIR] [--no-opt]
#
# Defaults: --target nodejs and --out-dir claricle-wasm/pkg (other targets
# default to claricle-wasm/pkg-<target>). The output directory is a build
# artifact and is gitignored; never commit it.
#
# The script:
#   1. builds the release wasm artifact with
#      cargo build --release --locked --target wasm32-unknown-unknown -p claricle-wasm;
#   2. runs the wasm-bindgen CLI matching the wasm-bindgen crate version in
#      Cargo.lock with --target <target> into the output directory;
#   3. runs wasm-opt -Oz on the emitted _bg.wasm when wasm-opt is available
#      (skip with --no-opt, or point WASM_OPT at a binary);
#   4. copies package.json, README.md and LICENSE into the output directory.
#
# Environment:
#   CARGO                     cargo executable (default: cargo)
#   WASM_BINDGEN               wasm-bindgen CLI (default: wasm-bindgen on PATH)
#   WASM_OPT                   wasm-opt executable (default: wasm-opt on PATH)
#   CC_wasm32_unknown_unknown  wasm32 C compiler for libz-sys
#   AR_wasm32_unknown_unknown  wasm32 archiver for libz-sys
#
# When CC_wasm32_unknown_unknown is unset the script probes Homebrew LLVM and
# clang on PATH for a wasm32-capable C compiler (Apple clang has no
# WebAssembly backend) and exports CC/AR for the cargo build.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: claricle-wasm/scripts/build-npm.sh [options]

Built the claricle-wasm npm package into claricle-wasm/pkg.

Options:
  --target nodejs|web|bundler  wasm-bindgen target (default: nodejs)
  --out-dir DIR                output directory
                               (default: claricle-wasm/pkg, or pkg-<target>)
  --no-opt                     skip wasm-opt -Oz
  -h, --help                   show this help

Environment:
  CARGO                     cargo executable (default: cargo)
  WASM_BINDGEN               wasm-bindgen CLI (default: wasm-bindgen on PATH)
  WASM_OPT                   wasm-opt executable (default: wasm-opt on PATH)
  CC_wasm32_unknown_unknown  wasm32 C compiler for libz-sys
  AR_wasm32_unknown_unknown  wasm32 archiver for libz-sys
EOF
}

target="nodejs"
out_dir=""
run_opt=1
while [ "$#" -gt 0 ]; do
  case "$1" in
    --target)
      [ "$#" -ge 2 ] || { echo "error: --target needs a value" >&2; exit 2; }
      target="$2"
      shift 2
      ;;
    --target=*)
      target="${1#--target=}"
      shift
      ;;
    --out-dir)
      [ "$#" -ge 2 ] || { echo "error: --out-dir needs a value" >&2; exit 2; }
      out_dir="$2"
      shift 2
      ;;
    --out-dir=*)
      out_dir="${1#--out-dir=}"
      shift
      ;;
    --no-opt)
      run_opt=0
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$target" in
  nodejs|web|bundler) ;;
  *)
    echo "error: unsupported wasm-bindgen target: $target (expected nodejs, web or bundler)" >&2
    exit 2
    ;;
esac

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
crate_dir="$(cd "$script_dir/.." && pwd)"
repo_root="$(cd "$crate_dir/.." && pwd)"

if [ -z "$out_dir" ]; then
  if [ "$target" = "nodejs" ]; then
    out_dir="$crate_dir/pkg"
  else
    out_dir="$crate_dir/pkg-$target"
  fi
fi

cargo_bin="${CARGO:-cargo}"
if ! command -v "$cargo_bin" >/dev/null 2>&1; then
  echo "error: cargo not found (CARGO=$cargo_bin)" >&2
  exit 1
fi

bindgen_bin="${WASM_BINDGEN:-wasm-bindgen}"
if ! command -v "$bindgen_bin" >/dev/null 2>&1; then
  echo "error: wasm-bindgen CLI not found (WASM_BINDGEN=$bindgen_bin)" >&2
  echo "  install the matching CLI with:" >&2
  echo "    cargo install wasm-bindgen-cli --version <version> --locked" >&2
  exit 1
fi

# The wasm-bindgen CLI must match the wasm-bindgen crate in Cargo.lock: the
# generated glue and the wasm binary share a bindgen schema version.
lock_version="$(awk '
  /^\[\[package\]\]/ { name = "" }
  /^name = "wasm-bindgen"$/ { name = "wasm-bindgen" }
  name == "wasm-bindgen" && /^version = / { gsub(/"/, "", $3); print $3; exit }
' "$repo_root/Cargo.lock")"
if [ -z "$lock_version" ]; then
  echo "error: could not find the wasm-bindgen version in $repo_root/Cargo.lock" >&2
  exit 1
fi
bindgen_version="$("$bindgen_bin" --version | awk '{print $2}')"
if [ "$bindgen_version" != "$lock_version" ]; then
  echo "error: wasm-bindgen CLI $bindgen_version does not match the Cargo.lock wasm-bindgen crate $lock_version" >&2
  echo "  install the matching CLI: cargo install wasm-bindgen-cli --version $lock_version --locked" >&2
  echo "  or set WASM_BINDGEN to a wasm-bindgen $lock_version binary" >&2
  exit 1
fi

# eikogram-emf pulls libz-sys, whose build script compiles zlib C for
# wasm32-unknown-unknown. Prefer an explicit CC_wasm32_unknown_unknown;
# otherwise probe for a wasm32-capable clang (Apple clang has no WebAssembly
# backend, Homebrew LLVM does).
if [ -z "${CC_wasm32_unknown_unknown:-}" ]; then
  for candidate in /opt/homebrew/opt/llvm/bin/clang /usr/local/opt/llvm/bin/clang; do
    if [ -x "$candidate" ] &&
      "$candidate" --target=wasm32-unknown-unknown -x c -c /dev/null -o /dev/null >/dev/null 2>&1; then
      export CC_wasm32_unknown_unknown="$candidate"
      break
    fi
  done
  if [ -z "${CC_wasm32_unknown_unknown:-}" ] && command -v clang >/dev/null 2>&1; then
    if clang --target=wasm32-unknown-unknown -x c -c /dev/null -o /dev/null >/dev/null 2>&1; then
      export CC_wasm32_unknown_unknown="$(command -v clang)"
    fi
  fi
  if [ -n "${CC_wasm32_unknown_unknown:-}" ] && [ -z "${AR_wasm32_unknown_unknown:-}" ]; then
    cc_dir="$(dirname "$CC_wasm32_unknown_unknown")"
    if [ -x "$cc_dir/llvm-ar" ]; then
      export AR_wasm32_unknown_unknown="$cc_dir/llvm-ar"
    fi
  fi
  if [ -n "${CC_wasm32_unknown_unknown:-}" ]; then
    echo "==> wasm32 C compiler: $CC_wasm32_unknown_unknown"
  fi
fi

target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
case "$target_dir" in
  /*) ;;
  *) target_dir="$repo_root/$target_dir" ;;
esac

echo "==> cargo build --release --locked --target wasm32-unknown-unknown -p claricle-wasm"
(cd "$repo_root" && "$cargo_bin" build --release --locked --target wasm32-unknown-unknown -p claricle-wasm)

wasm_input="$target_dir/wasm32-unknown-unknown/release/claricle_wasm.wasm"
if [ ! -f "$wasm_input" ]; then
  echo "error: expected wasm artifact not found: $wasm_input" >&2
  exit 1
fi

mkdir -p "$out_dir"
echo "==> wasm-bindgen $bindgen_version --target $target --out-dir $out_dir"
"$bindgen_bin" \
  --target "$target" \
  --out-name claricle_wasm \
  --out-dir "$out_dir" \
  "$wasm_input"

bg_wasm="$out_dir/claricle_wasm_bg.wasm"

if [ "$run_opt" -eq 1 ]; then
  wasm_opt_bin="${WASM_OPT:-}"
  if [ -z "$wasm_opt_bin" ] && command -v wasm-opt >/dev/null 2>&1; then
    wasm_opt_bin="$(command -v wasm-opt)"
  fi
  if [ -z "$wasm_opt_bin" ] || ! command -v "$wasm_opt_bin" >/dev/null 2>&1; then
    echo "==> wasm-opt not found; keeping the unoptimized wasm"
  elif [ ! -f "$bg_wasm" ]; then
    echo "warning: $bg_wasm not found; skipping wasm-opt" >&2
  else
    before="$(wc -c < "$bg_wasm" | tr -d ' ')"
    opt_tmp="$bg_wasm.opt.wasm"
    if "$wasm_opt_bin" -Oz "$bg_wasm" -o "$opt_tmp"; then
      after="$(wc -c < "$opt_tmp" | tr -d ' ')"
      mv "$opt_tmp" "$bg_wasm"
      echo "==> wasm-opt -Oz: $before -> $after bytes"
    else
      echo "warning: wasm-opt failed; keeping the unoptimized $bg_wasm" >&2
      rm -f "$opt_tmp"
    fi
  fi
fi

cp "$crate_dir/package.json" "$out_dir/package.json"
cp "$crate_dir/README.md" "$out_dir/README.md"
cp "$repo_root/LICENSE" "$out_dir/LICENSE"

echo "==> built the claricle-wasm $target package in $out_dir"
for file in "$out_dir"/*; do
  if [ -f "$file" ]; then
    printf '    %9s  %s\n' "$(wc -c < "$file" | tr -d ' ')" "$(basename "$file")"
  fi
done
