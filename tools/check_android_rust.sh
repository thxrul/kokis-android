#!/usr/bin/env bash
set -euo pipefail

# Multi-ABI Android Rust verification script for Kokis Mobile.
# Automatically discovers Android NDK, exports per-ABI clang/ar/linker variables,
# and runs cargo check + clippy across requested Android targets.

DEFAULT_TARGETS="aarch64-linux-android x86_64-linux-android armv7-linux-androideabi"
TARGETS="$DEFAULT_TARGETS"
API_LEVEL="28"

usage() {
  cat <<'EOF'
Usage: tools/check_android_rust.sh [OPTIONS]

Verify Rust cross-compilation and Clippy lints for Android ABIs against the local Android NDK.

Options:
  --targets "<list>"   Space- or comma-separated Android Rust target triples
                       (default: "aarch64-linux-android x86_64-linux-android armv7-linux-androideabi")
  --api <level>        Android API level for NDK clang wrappers (default: 28)
  -h, --help           Show this help text and exit
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --targets)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "error: --targets requires a non-empty value" >&2
        exit 2
      fi
      TARGETS="$2"
      shift 2
      ;;
    --targets=*)
      TARGETS="${1#*=}"
      if [[ -z "$TARGETS" ]]; then
        echo "error: --targets requires a non-empty value" >&2
        exit 2
      fi
      shift
      ;;
    --api)
      if [[ $# -lt 2 || -z "${2:-}" ]]; then
        echo "error: --api requires an integer value" >&2
        exit 2
      fi
      API_LEVEL="$2"
      shift 2
      ;;
    --api=*)
      API_LEVEL="${1#*=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if ! [[ "$API_LEVEL" =~ ^[0-9]+$ ]] || [[ "$API_LEVEL" -lt 21 ]]; then
  echo "error: --api must be an integer >= 21 (got: '$API_LEVEL')" >&2
  exit 2
fi

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd -- "${SCRIPT_DIR}/.." && pwd)"
cd "$REPO_ROOT"

discover_ndk() {
  local candidate
  for candidate in "${ANDROID_NDK_HOME:-}" "${NDK_HOME:-}" "${ANDROID_NDK_ROOT:-}"; do
    if [[ -n "$candidate" && -d "${candidate}/toolchains/llvm/prebuilt" ]]; then
      printf '%s\n' "$candidate"
      return 0
    fi
  done

  local sdk_root="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-/opt/android-sdk}}"
  local ndk_parent="${sdk_root}/ndk"
  if [[ -d "$ndk_parent" ]]; then
    local sorted_dirs dir_name
    if sort -V </dev/null >/dev/null 2>&1; then
      sorted_dirs="$(find "$ndk_parent" -mindepth 1 -maxdepth 1 -type d -exec basename {} \; | sort -V -r)"
    else
      sorted_dirs="$(find "$ndk_parent" -mindepth 1 -maxdepth 1 -type d -exec basename {} \; | sort -t. -k1,1nr -k2,2nr -k3,3nr)"
    fi
    while IFS= read -r dir_name; do
      if [[ -n "$dir_name" && -d "${ndk_parent}/${dir_name}/toolchains/llvm/prebuilt" ]]; then
        printf '%s\n' "${ndk_parent}/${dir_name}"
        return 0
      fi
    done <<< "$sorted_dirs"
  fi

  return 1
}

detect_host_tag() {
  local ndk_dir="$1"
  local prebuilt_dir="${ndk_dir}/toolchains/llvm/prebuilt"
  local os arch
  os="$(uname -s)"
  arch="$(uname -m)"

  case "${os}:${arch}" in
    Linux:x86_64)
      if [[ -d "${prebuilt_dir}/linux-x86_64" ]]; then
        printf '%s\n' "linux-x86_64"
        return 0
      fi
      ;;
    Darwin:arm64|Darwin:aarch64)
      if [[ -d "${prebuilt_dir}/darwin-arm64" ]]; then
        printf '%s\n' "darwin-arm64"
        return 0
      elif [[ -d "${prebuilt_dir}/darwin-x86_64" ]]; then
        printf '%s\n' "darwin-x86_64"
        return 0
      fi
      ;;
    Darwin:x86_64)
      if [[ -d "${prebuilt_dir}/darwin-x86_64" ]]; then
        printf '%s\n' "darwin-x86_64"
        return 0
      fi
      ;;
  esac

  echo "error: unsupported host (${os}/${arch}) or missing prebuilt LLVM toolchain under ${prebuilt_dir}" >&2
  return 1
}

clang_prefix_for_target() {
  case "$1" in
    aarch64-linux-android)
      printf '%s\n' "aarch64-linux-android"
      ;;
    x86_64-linux-android)
      printf '%s\n' "x86_64-linux-android"
      ;;
    armv7-linux-androideabi)
      printf '%s\n' "armv7a-linux-androideabi"
      ;;
    i686-linux-android)
      printf '%s\n' "i686-linux-android"
      ;;
    riscv64-linux-android)
      printf '%s\n' "riscv64-linux-android"
      ;;
    *)
      echo "error: unsupported Android Rust target triple: '$1'" >&2
      return 1
      ;;
  esac
}

NDK_DIR="$(discover_ndk)" || {
  echo "error: Android NDK not found. Set ANDROID_NDK_HOME, NDK_HOME, or install NDK under \${ANDROID_HOME:-/opt/android-sdk}/ndk/." >&2
  exit 1
}
HOST_TAG="$(detect_host_tag "$NDK_DIR")"
TOOLCHAIN_BIN="${NDK_DIR}/toolchains/llvm/prebuilt/${HOST_TAG}/bin"
LLVM_AR="${TOOLCHAIN_BIN}/llvm-ar"
LLVM_RANLIB="${TOOLCHAIN_BIN}/llvm-ranlib"

if [[ ! -x "$LLVM_AR" ]]; then
  echo "error: llvm-ar not found or not executable at ${LLVM_AR}" >&2
  exit 1
fi

export ANDROID_NDK_HOME="$NDK_DIR"

# Normalize comma-separated or whitespace-separated targets into a clean array.
TARGETS_NORMALIZED="$(printf '%s' "$TARGETS" | tr ',' ' ')"
TARGET_LIST=()
for t in $TARGETS_NORMALIZED; do
  TARGET_LIST+=("$t")
done

if [[ "${#TARGET_LIST[@]}" -eq 0 ]]; then
  echo "error: no Android targets specified" >&2
  exit 2
fi

echo "==> Kokis Mobile Android Rust Multi-ABI Verification"
echo "    NDK:      ${NDK_DIR}"
echo "    Host tag: ${HOST_TAG}"
echo "    API:      ${API_LEVEL}"
echo "    Targets:  ${TARGET_LIST[*]}"

if command -v rustup >/dev/null 2>&1; then
  INSTALLED_TARGETS="$(rustup target list --installed)"
  for target in "${TARGET_LIST[@]}"; do
    if ! printf '%s\n' "$INSTALLED_TARGETS" | grep -qx "$target"; then
      echo "error: Rust target '${target}' is not installed. Run: rustup target add ${target}" >&2
      exit 1
    fi
  done
fi

SUMMARY_LINES=()
TOTAL_START="$(date +%s)"

for target in "${TARGET_LIST[@]}"; do
  abi_start="$(date +%s)"
  clang_prefix="$(clang_prefix_for_target "$target")"
  clang_cc="${TOOLCHAIN_BIN}/${clang_prefix}${API_LEVEL}-clang"
  clang_cxx="${TOOLCHAIN_BIN}/${clang_prefix}${API_LEVEL}-clang++"

  if [[ ! -x "$clang_cc" ]]; then
    echo "error: clang wrapper not found or not executable at ${clang_cc}" >&2
    exit 1
  fi

  triple_upper="$(printf '%s' "$target" | tr 'a-z-' 'A-Z_')"
  triple_under="$(printf '%s' "$target" | tr '-' '_')"

  export "CARGO_TARGET_${triple_upper}_LINKER=${clang_cc}"
  export "CC_${triple_under}=${clang_cc}"
  export "AR_${triple_under}=${LLVM_AR}"
  if [[ -x "$clang_cxx" ]]; then
    export "CXX_${triple_under}=${clang_cxx}"
  fi
  if [[ -x "$LLVM_RANLIB" ]]; then
    export "RANLIB_${triple_under}=${LLVM_RANLIB}"
  fi

  echo ""
  echo "========================================================================"
  echo "[${target}] Linker/CC: ${clang_cc}"
  echo "[${target}] AR:        ${LLVM_AR}"
  echo "========================================================================"

  echo "[${target}] (1/3) cargo check -p kyuutube-audio-spike --no-default-features"
  cargo check --target "$target" -p kyuutube-audio-spike --no-default-features

  echo "[${target}] (2/3) cargo check plugins + kokis-mobile"
  cargo check --target "$target" \
    -p tauri-plugin-kokis-audio \
    -p tauri-plugin-kokis-auth \
    -p tauri-plugin-kokis-platform \
    -p kokis-mobile

  echo "[${target}] (3/3) cargo clippy plugins + kokis-mobile --lib -- -D warnings"
  cargo clippy --target "$target" \
    -p tauri-plugin-kokis-audio \
    -p tauri-plugin-kokis-auth \
    -p tauri-plugin-kokis-platform \
    -p kokis-mobile \
    --lib -- -D warnings

  abi_elapsed="$(( $(date +%s) - abi_start ))"
  SUMMARY_LINES+=("  PASS  ${target}  (api=${API_LEVEL}, audio-spike + 3 plugins + kokis-mobile check/clippy, ${abi_elapsed}s)")
done

TOTAL_ELAPSED="$(( $(date +%s) - TOTAL_START ))"

echo ""
echo "========================================================================"
echo "Android Rust Multi-ABI Verification Summary (NDK $(basename "$NDK_DIR"), ${TOTAL_ELAPSED}s total)"
echo "========================================================================"
for line in "${SUMMARY_LINES[@]}"; do
  echo "$line"
done
echo "ALL ${#TARGET_LIST[@]} ANDROID ABI TARGETS PASSED."
