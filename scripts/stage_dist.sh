#!/usr/bin/env bash
set -euo pipefail

# Stage built drop-in Rust .so planks from sibling repos into <repo>/dist/
# with exact SONAME symlinks matching ffths-core/src/planks.rs.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
WORKSPACE_ROOT="${FFTHS_ROOT:-$(dirname "${REPO_DIR}")}"
DIST_DIR="${FFTHS_DIST:-${REPO_DIR}/dist}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --root)
      WORKSPACE_ROOT="$2"
      shift 2
      ;;
    --dist)
      DIST_DIR="$2"
      shift 2
      ;;
    -h|--help)
      echo "usage: $0 [--root <workspace_root>] [--dist <dist_dir>]"
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      exit 2
      ;;
  esac
done

# id|repo_dir|soname
DROPIN_PLANKS=(
  "subrs|subass-rs|libass.so.9"
  "vmafrs|vmafrs|libvmaf.so.3"
  "soxrrs|soxrrs|libsoxr.so.0"
  "zimgrs|zimgrs|libzimg.so.2"
  "vidstabrs|vidstabrs|libvidstab.so.1.1"
  "rubberbandrs|rubberbandrs|librubberband.so.2"
  "chromaprintrs|chromaprintrs|libchromaprint.so.1"
  "mysofars|mysofars|libmysofa.so.1"
  "rnnoisers|rnnoisers|libbs2b.so.0"
  "lamers|lamers|libmp3lame.so.0"
  "aribrs|aribrs|libzvbi.so.0"
  "srtrs|srtrs|libsrt.so.1.5"
  "ristrs|ristrs|librist.so.4"
  "placebors|placebors|libplacebo.so.338"
  "opticalrs|opticalrs|libbluray.so.2"
)

mkdir -p "${DIST_DIR}"

find_so() {
  local repo_path="$1"
  local id="$2"
  local soname="$3"
  local rel="${repo_path}/target/release"
  if [[ ! -d "${rel}" ]]; then
    return 1
  fi
  local stem="${id//-/_}"
  for candidate in \
    "${rel}/${soname}" \
    "${rel}/lib${stem}.so" \
    "${rel}/lib${stem}_capi.so" \
    "${rel}/lib${id}.so"; do
    if [[ -f "${candidate}" ]]; then
      echo "${candidate}"
      return 0
    fi
  done
  local found
  found="$(find "${rel}" -maxdepth 1 -type f -name "lib*${stem}*.so" | head -n 1 || true)"
  if [[ -n "${found}" ]]; then
    echo "${found}"
    return 0
  fi
  return 1
}

staged=0
missing=0
printf "%-15s %-18s %-10s %s\n" "PLANK" "SONAME" "STATUS" "DT_NEEDED / SOURCE"
printf "%-15s %-18s %-10s %s\n" "-----" "------" "------" "------------------"

for entry in "${DROPIN_PLANKS[@]}"; do
  IFS='|' read -r id repo_dir soname <<< "${entry}"
  repo_path="${WORKSPACE_ROOT}/${repo_dir}"
  if so_path="$(find_so "${repo_path}" "${id}" "${soname}")"; then
    ln -sfn "${so_path}" "${DIST_DIR}/${soname}"
    needed=""
    if command -v readelf >/dev/null 2>&1; then
      needed="$(readelf -d "${so_path}" 2>/dev/null | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p' | paste -sd, - || true)"
    fi
    if [[ -n "${needed}" ]]; then
      printf "%-15s %-18s %-10s %s\n" "${id}" "${soname}" "STAGED" "${needed}"
    else
      printf "%-15s %-18s %-10s %s\n" "${id}" "${soname}" "STAGED" "${so_path}"
    fi
    staged=$((staged + 1))
  else
    printf "%-15s %-18s %-10s %s\n" "${id}" "${soname}" "MISSING" "${repo_path}"
    missing=$((missing + 1))
  fi
done

echo ""
echo "Staged ${staged}/${#DROPIN_PLANKS[@]} drop-in SONAMEs into ${DIST_DIR} (${missing} missing)."
