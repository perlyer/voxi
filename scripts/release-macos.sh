#!/usr/bin/env bash
set -euo pipefail

# Build Voxi macOS Apple Silicon (.dmg + .sha256) locally and upload to GitHub Release.
# Usage:
#   ./scripts/release-macos.sh [vX.Y.Z] [--skip-upload] [--bundles dmg|app|all]
#
# Optional env vars:
#   APPLE_SIGNING_IDENTITY  - Developer ID identity (defaults to ad-hoc "-" from tauri.conf.json)
#   GITHUB_REPO             - defaults to perlyer/voxi

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: scripts/release-macos.sh must be run on macOS." >&2
  exit 1
fi

TAG=""
SKIP_UPLOAD=0
BUNDLES="dmg"
TARGET="aarch64-apple-darwin"
GITHUB_REPO="${GITHUB_REPO:-perlyer/voxi}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-upload)
      SKIP_UPLOAD=1
      shift
      ;;
    --bundles)
      BUNDLES="${2:?missing value for --bundles}"
      shift 2
      ;;
    -h|--help)
      sed -n '3,10p' "$0"
      exit 0
      ;;
    v*)
      TAG="$1"
      shift
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

for cmd in jq npm cargo rustup shasum; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "Error: required tool '$cmd' not found in PATH." >&2
    exit 1
  fi
done

VERSION="$(jq -r '.version' apps/desktop/src-tauri/tauri.conf.json)"
if [[ -z "$VERSION" || "$VERSION" == "null" ]]; then
  echo "Error: could not read version from apps/desktop/src-tauri/tauri.conf.json" >&2
  exit 1
fi
TAG="${TAG:-v${VERSION}}"

if [[ "$TAG" != "v${VERSION}" ]]; then
  echo "Warning: requested tag '$TAG' differs from tauri.conf.json version 'v${VERSION}'." >&2
fi

if ! rustup target list --installed | grep -qx "$TARGET"; then
  echo "==> Installing Rust target ${TARGET}..."
  rustup target add "$TARGET"
fi

echo "==> Building Voxi ${TAG} (${TARGET}, bundles=${BUNDLES})..."
if [[ ! -d apps/desktop/node_modules ]]; then
  npm --prefix apps/desktop ci
fi
npm --prefix apps/desktop run tauri -- build --target "$TARGET" --bundles "$BUNDLES"

OUT_DIR="${ROOT_DIR}/target/release-macos/${TAG}"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

shopt -s nullglob
DMG_FILES=(target/"${TARGET}"/release/bundle/dmg/*.dmg)
shopt -u nullglob

if [[ ${#DMG_FILES[@]} -eq 0 ]]; then
  echo "Error: no .dmg artifact found under target/${TARGET}/release/bundle/dmg/" >&2
  exit 1
fi

for dmg in "${DMG_FILES[@]}"; do
  cp -f "$dmg" "$OUT_DIR/"
done

(
  cd "$OUT_DIR"
  for f in *.dmg; do
    shasum -a 256 "$f" > "${f}.sha256"
  done
)

echo "==> Prepared macOS release artifacts in ${OUT_DIR}:"
ls -lh "$OUT_DIR"
cat "$OUT_DIR"/*.sha256

UPLOAD_FILES=("$OUT_DIR"/*.dmg "$OUT_DIR"/*.dmg.sha256)

if [[ "$SKIP_UPLOAD" -eq 1 ]]; then
  echo "==> --skip-upload set. Upload manually with:"
  echo "    gh release upload ${TAG} -R ${GITHUB_REPO} ${UPLOAD_FILES[*]} --clobber"
  exit 0
fi

if ! command -v gh >/dev/null 2>&1; then
  echo "Error: 'gh' CLI not found. Install it or run with --skip-upload." >&2
  exit 1
fi

echo "==> Uploading artifacts to GitHub Release ${GITHUB_REPO}@${TAG}..."
if ! gh release view "$TAG" -R "$GITHUB_REPO" >/dev/null 2>&1; then
  echo "==> Release ${TAG} does not exist yet; creating it..."
  gh release create "$TAG" -R "$GITHUB_REPO" --title "Voxi ${TAG}" --generate-notes
fi

gh release upload "$TAG" -R "$GITHUB_REPO" "${UPLOAD_FILES[@]}" --clobber
echo "==> Done! https://github.com/${GITHUB_REPO}/releases/tag/${TAG}"
