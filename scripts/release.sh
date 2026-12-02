#!/bin/bash
#
# scripts/release.sh - Release management for OxidizedBASIC
#
# Usage:
#   scripts/release.sh              Show current version and status
#   scripts/release.sh tag          Tag the current commit and push
#   scripts/release.sh package      Build the distribution zip, installer pkg and source zip
#   scripts/release.sh release      Create GitHub release and upload assets
#   scripts/release.sh cask         Update the Homebrew cask with the correct version and SHA256
#   scripts/release.sh all          Run all steps: tag, release and cask update
#
# The version is the workspace version in Cargo.toml (the same one make_app.sh
# writes into the bundle). Bump it there before tagging.
#
# Release notes: the release body comes from ReleaseNotes/v<version>.md when
# that file exists (commit it with the version bump). Without it, notes are
# generated into dist/ with a Highlights placeholder plus the commit log since
# the previous tag. Curate them afterwards with:
#   gh release edit v<version> --notes-file ReleaseNotes/v<version>.md
#
# Requires: gh (GitHub CLI), authenticated via `gh auth login`
#
# The .pkg is unsigned unless INSTALLER_IDENTITY names a "Developer ID
# Installer" certificate:  INSTALLER_IDENTITY="Developer ID Installer: ..." \
#                          scripts/release.sh package
#
# Not done here: Developer ID signing and notarisation. The bundle is ad-hoc
# signed, which runs on the build Mac only (see scripts/make_app.sh).
#

set -euo pipefail

cd "$(dirname "$0")/.."

APP_NAME="OxidizedBASIC"
REPO="kdekorte/OxidizedBASIC"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
TAG="v${VERSION}"
CASK="Casks/oxidizedbasic.rb"
ZIP="${APP_NAME}-${VERSION}.zip"
PKG="${APP_NAME}-${VERSION}.pkg"
SRC="${APP_NAME}-${VERSION}-source.zip"
ZIP_URL="https://github.com/${REPO}/releases/download/${TAG}/${ZIP}"
PKG_URL="https://github.com/${REPO}/releases/download/${TAG}/${PKG}"
SRC_URL="https://github.com/${REPO}/releases/download/${TAG}/${SRC}"

info()    { printf "\033[1;34m==>\033[0m \033[1m%s\033[0m\n" "$1"; }
success() { printf "\033[1;32m==>\033[0m \033[1m%s\033[0m\n" "$1"; }
error()   { printf "\033[1;31mError:\033[0m %s\n" "$1" >&2; exit 1; }

require_git() {
    git rev-parse --git-dir >/dev/null 2>&1 \
        || error "Not a git repository. Run: git init && git add -A && git commit -m 'Initial commit', then create ${REPO} on GitHub."
}

show_status() {
    info "OxidizedBASIC release status"
    echo "  Version:     ${VERSION}"
    echo "  Tag:         ${TAG}"
    echo "  Cask:        ${CASK}"
    echo "  Zip URL:     ${ZIP_URL}"
    echo "  Pkg URL:     ${PKG_URL}"
    echo "  Src URL:     ${SRC_URL}"
    echo ""

    if git rev-parse "${TAG}" >/dev/null 2>&1; then
        success "Tag ${TAG} exists locally"
    else
        echo "  Tag ${TAG} has not been created yet"
    fi

    if command -v gh >/dev/null 2>&1; then
        if gh release view "${TAG}" --repo "${REPO}" >/dev/null 2>&1; then
            success "GitHub release ${TAG} exists"
        else
            echo "  GitHub release ${TAG} has not been created yet"
        fi
    fi
}

do_tag() {
    info "Tagging release ${TAG}"
    require_git

    if git rev-parse "${TAG}" >/dev/null 2>&1; then
        error "Tag ${TAG} already exists. Bump the version in Cargo.toml [workspace.package] first."
    fi

    if ! git diff --quiet || ! git diff --cached --quiet; then
        error "Working tree is dirty. Commit all changes before tagging."
    fi

    git tag -a "${TAG}" -m "Release ${VERSION}"
    info "Pushing tag ${TAG} to origin"
    git push origin "${TAG}"
    success "Tag ${TAG} created and pushed"
}

# Build the distribution artifacts in dist/: the ditto zip of the app bundle
# (its signature survives; used by the Homebrew cask) and the source archive.
do_package() {
    info "Building distribution package"
    require_git
    scripts/make_app.sh
    mkdir -p dist
    rm -f "dist/${ZIP}"
    ditto -c -k --sequesterRsrc --keepParent "dist/${APP_NAME}.app" "dist/${ZIP}"
    success "Created dist/${ZIP}"

    # The installer: puts the app in /Applications. Unsigned, as the app is
    # ad-hoc signed; set INSTALLER_IDENTITY to a "Developer ID Installer: ..."
    # certificate name to sign it.
    info "Building installer package"
    rm -f "dist/${PKG}"
    local sign=()
    if [ -n "${INSTALLER_IDENTITY:-}" ]; then
        sign=(--sign "${INSTALLER_IDENTITY}")
    fi
    pkgbuild \
        --identifier "com.oxidizedbasic.ide" \
        --version "${VERSION}" \
        --install-location "/Applications" \
        --component "dist/${APP_NAME}.app" \
        ${sign[@]+"${sign[@]}"} \
        "dist/${PKG}"
    success "Created dist/${PKG}"

    # Source archive: from the release tag when it exists, otherwise HEAD
    if git rev-parse "${TAG}" >/dev/null 2>&1; then
        info "Building source package from ${TAG}"
        git archive --format=zip --output="dist/${SRC}" "${TAG}"
    else
        info "Building source package from HEAD"
        git archive --format=zip --output="dist/${SRC}" HEAD
    fi
    success "Created dist/${SRC}"
}


do_release() {
    info "Creating GitHub release ${TAG}"
    require_git
    command -v gh >/dev/null 2>&1 || error "GitHub CLI (gh) is required. Install with: brew install gh"
    gh auth status >/dev/null 2>&1 || error "Not authenticated. Run: gh auth login"

    if ! git rev-parse "${TAG}" >/dev/null 2>&1; then
        error "Tag ${TAG} does not exist. Run 'scripts/release.sh tag' first."
    fi

    if gh release view "${TAG}" --repo "${REPO}" >/dev/null 2>&1; then
        error "GitHub release ${TAG} already exists. Bump the version in Cargo.toml first."
    fi

    do_package

    for artifact in "dist/${ZIP}" "dist/${PKG}" "dist/${SRC}"; do
        [ -f "${artifact}" ] || error "Package '${artifact}' not found after build."
    done

    # Release notes: a curated file at ReleaseNotes/v<version>.md is used as the
    # release body. Without one, notes are generated (a Highlights section to
    # edit plus every commit since the previous tag), so a release is never
    # published without notes.
    NOTES="ReleaseNotes/${TAG}.md"
    if [ ! -f "${NOTES}" ]; then
        mkdir -p dist
        GENERATED_NOTES="dist/release-notes-${TAG}.md"
        {
            echo "## What's New in OxidizedBASIC ${VERSION}"
            echo
            echo "<!-- Edit ReleaseNotes/${TAG}.md before releasing to curate these highlights. -->"
            echo
            echo "## Changes"
            echo
            if PREV_TAG=$(git describe --abbrev=0 --tags "${TAG}^" 2>/dev/null); then
                git log --oneline --no-merges "${PREV_TAG}..${TAG}" | sed 's/^/- /'
            else
                git log --oneline --no-merges "${TAG}" | head -50 | sed 's/^/- /'
            fi
        } > "${GENERATED_NOTES}"
        info "No curated notes at ${NOTES}; generated ${GENERATED_NOTES}"
        NOTES="${GENERATED_NOTES}"
    fi

    info "Uploading ${ZIP}, ${PKG} and ${SRC} to release ${TAG}"
    gh release create "${TAG}" \
        --repo "${REPO}" \
        --title "OxidizedBASIC ${VERSION}" \
        --notes-file "${NOTES}" \
        "dist/${ZIP}" \
        "dist/${PKG}" \
        "dist/${SRC}"

    success "Release ${TAG} created:"
    echo "  ${ZIP_URL}"
    echo "  ${PKG_URL}"
    echo "  ${SRC_URL}"
}

ensure_cask() {
    if [ ! -f "${CASK}" ]; then
        info "Creating cask template ${CASK}"
        mkdir -p Casks
        cat > "${CASK}" <<EOF
cask "oxidizedbasic" do
  version "${VERSION}"
  # Re-generate for every release with scripts/release.sh (it prints the sha256)
  sha256 ":no-check"

  url "https://github.com/${REPO}/releases/download/v#{version}/OxidizedBASIC-#{version}.zip"
  name "OxidizedBASIC"
  desc "BASIC compiler and IDE with a form designer"
  homepage "https://github.com/${REPO}"

  app "OxidizedBASIC.app"

  zap trash: [
    "~/Library/Preferences/com.oxidizedbasic.ide.plist",
  ]
end
EOF
    fi
}

do_cask() {
    info "Updating Homebrew cask for ${TAG}"
    require_git

    if ! git rev-parse "${TAG}" >/dev/null 2>&1; then
        error "Tag ${TAG} does not exist. Run 'scripts/release.sh tag' first."
    fi

    ensure_cask

    info "Downloading ${ZIP} to compute SHA256..."
    SHA256=$(curl -sfL "${ZIP_URL}" | shasum -a 256 | awk '{print $1}')

    # An empty download hashes to e3b0c442...; treat it as missing.
    if [ -z "${SHA256}" ] || [ "${#SHA256}" -ne 64 ] || [ "${SHA256}" = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855" ]; then
        error "Failed to download ${ZIP_URL}. Has the release been published? Run 'scripts/release.sh release' first."
    fi

    info "SHA256: ${SHA256}"
    sed -i '' "s|^  version \".*\"|  version \"${VERSION}\"|" "${CASK}"
    sed -i '' "s|^  sha256 \".*\"|  sha256 \"${SHA256}\"|" "${CASK}"

    success "Cask updated:"
    echo "  Version: ${VERSION}"
    echo "  SHA256:  ${SHA256}"
    echo ""
    echo "Don't forget to commit the updated cask:"
    echo "  git add ${CASK}"
    echo "  git commit -m \"Update cask for ${VERSION}\""
    echo "  git push"
}

do_all() {
    do_tag
    echo ""
    do_release
    echo ""
    do_cask
}

case "${1:-status}" in
    status)  show_status ;;
    tag)     do_tag ;;
    package) do_package ;;
    release) do_release ;;
    cask)    do_cask ;;
    all)     do_all ;;
    *)
        echo "Unknown command: $1"
        echo ""
        echo "Usage: scripts/release.sh [status|tag|package|release|cask|all]"
        echo "  status    Show version and release status (default)"
        echo "  tag       Tag the current commit and push"
        echo "  package   Build the app zip, installer pkg and source zip in dist/"
        echo "  release   Create the GitHub release and upload the assets"
        echo "  cask      Update the Homebrew cask version and SHA256"
        echo "  all       Run tag, release and cask in sequence"
        exit 1
        ;;
esac
