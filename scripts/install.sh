#!/bin/sh
# screencomp installer.
#
# Detect the host platform, download the matching prebuilt binary from the
# GitHub release, verify its SHA-256 checksum, and install it onto your PATH.
#
# Install the latest release:
#   curl -fsSL https://raw.githubusercontent.com/nickderobertis/screencomp/main/scripts/install.sh | sh
#
# Pin a version or choose where it lands (flags win over the env vars):
#   curl -fsSL .../install.sh | sh -s -- --version v0.1.0 --to ~/.local/bin
#
# Equivalent environment variables: SCREENCOMP_VERSION, SCREENCOMP_INSTALL_DIR.
# Resolving "latest" calls the unauthenticated GitHub API, which rate-limits per
# IP and 403s on shared/proxied egress (CI, Codespaces, corporate networks). Set
# GITHUB_TOKEN to lift the limit, or sidestep the lookup by pinning --version.
#
# Covers Linux (x86_64, arm64), Apple Silicon macOS (arm64) and Windows x86_64
# under a POSIX shell (Git Bash / MSYS / WSL). Intel macOS is no longer supported. For native Windows PowerShell or unpublished targets,
# build from source: cargo install --git https://github.com/nickderobertis/screencomp --locked screencomp.
#
# SCREENCOMP_INSTALL_DOWNLOADER names a script taking `<url> <destination>` that
# replaces curl/wget and exits 4 for an HTTP 404; this repository's own workflows
# pass scripts/download.sh.
#
# A release is published before release.yml uploads its archives, so an archive
# or checksum answering 404 is polled until a deadline fixed when the install
# starts (SCREENCOMP_INSTALL_PUBLISH_WAIT seconds, default 600), then fails
# naming the version and the asset. A release lookup answering 404 fails at once.
# The script itself stays standalone, because it is usually piped from the web.
#
# Like the tool it installs, this script never proceeds silently: it aborts
# rather than install a binary it cannot checksum-verify.

set -eu

REPO="nickderobertis/screencomp"
GITHUB_URL="${SCREENCOMP_INSTALL_GITHUB_URL:-https://github.com}"
GITHUB_API_URL="${SCREENCOMP_INSTALL_GITHUB_API_URL:-https://api.github.com}"
DOWNLOADER="${SCREENCOMP_INSTALL_DOWNLOADER:-}"
for _base_url in "$GITHUB_URL" "$GITHUB_API_URL"; do
    case "$_base_url" in
        http://* | https://*) ;;
        *) printf 'error: expected an http(s) base URL, got: %s; correct or unset SCREENCOMP_INSTALL_GITHUB_URL and SCREENCOMP_INSTALL_GITHUB_API_URL\n' "$_base_url" >&2; exit 1 ;;
    esac
done
# How long, in seconds from the start of the install, a release's archive and
# checksum may answer 404 before the install gives up on them. release.yml
# creates the release first and uploads its assets once every platform has
# built: its runs for v0.5.1 and v0.5.2 uploaded them 4m36s and 4m16s after
# publishing, so 600s is twice that window. The retry knobs pace that polling,
# in milliseconds, as action.yml's do; tests shrink all three.
PUBLISH_WAIT="${SCREENCOMP_INSTALL_PUBLISH_WAIT:-600}"
RETRY_BASE_MS="${SCREENCOMP_INSTALL_RETRY_BASE_MS:-2000}"
RETRY_CAP_MS="${SCREENCOMP_INSTALL_RETRY_CAP_MS:-30000}"
for _setting in PUBLISH_WAIT:"$PUBLISH_WAIT" RETRY_BASE_MS:"$RETRY_BASE_MS" RETRY_CAP_MS:"$RETRY_CAP_MS"; do
    _value="${_setting#*:}"
    # Nine digits at most keeps the backoff doubling inside shell arithmetic.
    case "$_value" in
        '' | 0* | *[!0-9]* | ??????????*)
            printf "error: SCREENCOMP_INSTALL_%s must be a positive integer of at most 9 digits, got '%s'; correct or unset it\n" "${_setting%%:*}" "$_value" >&2
            exit 1
            ;;
    esac
done
BIN="screencomp"
# Overridden to `screencomp.exe` on Windows targets by detect_target.
BIN_FILE="$BIN"

say() { printf '%s\n' "$*" >&2; }
err() { printf 'error: %s\n' "$*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

usage() {
    cat >&2 <<EOF
Install the prebuilt screencomp binary.

Usage: install.sh [--version <tag>] [--to <dir>]

  --version <tag>   Release tag to install, e.g. v0.1.0 (default: latest).
  --to <dir>        Install directory (default: ~/.local/bin).
  --list-assets     Print this host's release asset names for --version, one per line.
  -h, --help        Show this help.

Environment: SCREENCOMP_VERSION, SCREENCOMP_INSTALL_DIR, GITHUB_TOKEN.
EOF
}

# Map `uname` output to a published Rust target triple, archive extension, and
# (on Windows) the `.exe` binary name. Unsupported pairs abort with guidance.
detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os" in
        Linux) os_part="unknown-linux-gnu"; ext="tar.gz" ;;
        Darwin) os_part="apple-darwin"; ext="tar.gz" ;;
        MINGW* | MSYS* | CYGWIN* | Windows_NT)
            os_part="pc-windows-msvc"; ext="zip"; BIN_FILE="${BIN}.exe" ;;
        *) err "unsupported operating system: $os" ;;
    esac

    case "$arch" in
        x86_64 | amd64) arch_part="x86_64" ;;
        arm64 | aarch64) arch_part="aarch64" ;;
        *) err "unsupported architecture: $arch" ;;
    esac

    # A Rosetta-translated shell on Apple Silicon reports x86_64; the native
    # arm64 binary is the one to install there.
    if [ "$os" = "Darwin" ] && [ "$arch_part" = "x86_64" ] \
        && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = "1" ]; then
        arch_part="aarch64"
    fi

    # macOS releases ship Apple Silicon only.
    if [ "$os_part" = "apple-darwin" ] && [ "$arch_part" != "aarch64" ]; then
        err "Intel macOS is no longer supported; prebuilt macOS binaries are Apple Silicon (arm64) only. Build from source: cargo install --git https://github.com/$REPO --locked $BIN"
    fi

    # The release matrix publishes Windows for x86_64 only.
    if [ "$ext" = "zip" ] && [ "$arch_part" != "x86_64" ]; then
        err "no prebuilt Windows binary for $arch; build from source: cargo install --git https://github.com/$REPO --locked $BIN"
    fi

    TARGET="${arch_part}-${os_part}"
    EXT="$ext"
}

# Fetch a URL to stdout. Used only for the GitHub API call, so it carries the
# optional token; release-asset downloads stay tokenless to avoid sending an
# Authorization header to the redirected (signed) asset URL.
api_get() {
    _url="$1"
    if [ "$DL" = "external" ]; then
        _body_file="$(mktemp)" || return 1
        if SCREENCOMP_DOWNLOAD_BEARER_TOKEN="${GITHUB_TOKEN:-}" bash "$DOWNLOADER" "$_url" "$_body_file"; then
            cat "$_body_file"
            rm -f "$_body_file"
        else
            rm -f "$_body_file"
            return 1
        fi
    elif [ "$DL" = "curl" ]; then
        if [ -n "${GITHUB_TOKEN:-}" ]; then
            curl -fsSL -H "Authorization: Bearer $GITHUB_TOKEN" "$_url"
        else
            curl -fsSL "$_url"
        fi
    else
        if [ -n "${GITHUB_TOKEN:-}" ]; then
            wget --header="Authorization: Bearer $GITHUB_TOKEN" -qO- "$_url"
        else
            wget -qO- "$_url"
        fi
    fi
}

# Download a release asset (follows redirects) to a file. Returns 4 for an
# HTTP 404, whose fetcher output is dropped because fetch_asset reports it, and
# another non-zero status, with that output, for any other failure.
download() {
    _url="$1"
    _out="$2"
    _rc=0
    # A sibling of the destination, which lives in the install's own temporary
    # directory, so capturing diagnostics adds no failure path of its own.
    _errors="${_out}.errors"
    if [ "$DL" = "external" ]; then
        SCREENCOMP_DOWNLOAD_BEARER_TOKEN="" bash "$DOWNLOADER" "$_url" "$_out" 2>"$_errors" || _rc=$?
    elif [ "$DL" = "curl" ]; then
        # `-o <dest> <url>` stays at arguments 2-4, as in action.yml: the release
        # forge-transport doubles (scripts/release-artifact.mjs) read it there.
        _status="$(curl -fsSL -o "$_out" "$_url" -w '%{http_code}' 2>"$_errors")" || _rc=$?
        [ "$_rc" -ne 22 ] || [ "$_status" != 404 ] || _rc=4
    else
        # -S prints the response status lines, which name a 404 for GNU wget and
        # BusyBox alike; wget's own exit code does not, and its 4 means a
        # network failure, so only a parsed 404 may return 4.
        wget -q -S -O "$_out" "$_url" 2>"$_errors" || _rc=$?
        if [ "$_rc" -ne 0 ]; then
            _status="$(awk '{ for (i = 1; i < NF; i++) if ($i ~ /^HTTP\/[0-9.]+$/) code = $(i + 1) } END { print code }' "$_errors")"
            if [ "$_status" = 404 ]; then
                _rc=4
            elif [ "$_rc" -eq 4 ]; then
                _rc=1
            fi
        fi
    fi
    [ "$_rc" -eq 0 ] || [ "$_rc" -eq 4 ] || cat "$_errors" >&2
    rm -f "$_errors"
    return "$_rc"
}

# fetch_asset <label> <url> <destination> <failure message>
# A 404 means the release exists but release.yml has not uploaded this asset
# yet: retry it with capped backoff until PUBLISH_DEADLINE, never sleeping past
# it, then fail naming the version and the asset. The wait itself is silent, so
# a delayed install that succeeds prints no more than a prompt one. Any other
# failure stops.
fetch_asset() {
    _label="$1"
    _asset_url="$2"
    _dest="$3"
    _delay_ms="$RETRY_BASE_MS"
    while :; do
        _rc=0
        download "$_asset_url" "$_dest" || _rc=$?
        [ "$_rc" -ne 0 ] || return 0
        rm -f "$_dest"
        [ "$_rc" -eq 4 ] || err "$4"
        _left=$((PUBLISH_DEADLINE - $(date +%s)))
        [ "$_left" -gt 0 ] \
            || err "${_label} of release ${version} is still not found (HTTP 404) ${PUBLISH_WAIT}s after the install started; the release may never have uploaded it: ${_asset_url}. ACTION: check that release's assets, or pin --version to a release that has them"
        [ "$_delay_ms" -le "$RETRY_CAP_MS" ] || _delay_ms="$RETRY_CAP_MS"
        _sleep_ms="$_delay_ms"
        [ "$_sleep_ms" -le $((_left * 1000)) ] || _sleep_ms=$((_left * 1000))
        sleep "$(printf '%d.%03d' $((_sleep_ms / 1000)) $((_sleep_ms % 1000)))"
        _delay_ms=$((_delay_ms * 2))
    done
}

# Resolve the latest release tag by reading "tag_name" from the GitHub API.
latest_tag() {
    _body="$(api_get "$GITHUB_API_URL/repos/$REPO/releases/latest")" \
        || err "could not query the latest release. The unauthenticated GitHub API
       rate-limits per IP and 403s on shared/proxied egress (CI, Codespaces,
       corporate networks). Set GITHUB_TOKEN, or skip the lookup entirely by
       pinning a version: install.sh --version vX.Y.Z (see the Releases page)."
    _tag="$(printf '%s\n' "$_body" \
        | grep -m1 '"tag_name"' \
        | sed -E 's/.*"tag_name":[[:space:]]*"([^"]+)".*/\1/')"
    [ -n "$_tag" ] || err "could not parse the latest release tag from the GitHub API"
    printf '%s\n' "$_tag"
}

# Print the SHA-256 of a file using whichever tool is available. Aborts when
# none is found rather than skip verification.
sha256_of() {
    _f="$1"
    if have sha256sum; then
        sha256sum "$_f" | awk '{print $1}'
    elif have shasum; then
        shasum -a 256 "$_f" | awk '{print $1}'
    elif have openssl; then
        openssl dgst -sha256 "$_f" | awk '{print $NF}'
    else
        err "no SHA-256 tool (need sha256sum, shasum, or openssl); refusing to install unverified"
    fi
}

extract() {
    _archive="$1"
    _dest="$2"
    case "$_archive" in
        *.tar.gz) tar -xzf "$_archive" -C "$_dest" ;;
        *.zip)
            if have unzip; then
                unzip -q "$_archive" -d "$_dest"
            else
                # Some Git for Windows versions ship no unzip. Windows' own tar.exe
                # reads zip; Git Bash's `tar` is GNU tar, which does not.
                "$(cygpath -S)/tar.exe" -xf "$(cygpath -w "$_archive")" -C "$(cygpath -w "$_dest")" \
                    || err "could not extract $_archive; fix the error above, or install 'unzip', then rerun"
            fi ;;
        *) err "unknown archive type: $_archive" ;;
    esac
}

main() {
    version="${SCREENCOMP_VERSION:-}"
    bindir="${SCREENCOMP_INSTALL_DIR:-}"
    list_assets=""

    while [ $# -gt 0 ]; do
        case "$1" in
            --version) version="${2:?--version needs a value}"; shift 2 ;;
            --version=*) version="${1#*=}"; shift ;;
            --to | --bin-dir) bindir="${2:?--to needs a value}"; shift 2 ;;
            --to=* | --bin-dir=*) bindir="${1#*=}"; shift ;;
            --list-assets) list_assets=1; shift ;;
            -h | --help) usage; exit 0 ;;
            *) err "unknown option: $1 (try --help)" ;;
        esac
    done

    [ -n "$bindir" ] || bindir="${HOME}/.local/bin"

    detect_target

    if [ -n "$list_assets" ]; then
        [ -n "$version" ] || err "--list-assets needs --version <tag>; rerun with the release tag, e.g. --version v0.1.0"
        case "$version" in
            *[!A-Za-z0-9._+-]*) err "invalid release tag for --list-assets: $version; pass a tag such as v0.1.0" ;;
        esac
        printf '%s\n' "${BIN}-${version}-${TARGET}.${EXT}" "${BIN}-${version}-${TARGET}.sha256"
        exit 0
    fi

    if [ -n "$DOWNLOADER" ]; then
        DL="external"
    elif have curl; then
        DL="curl"
    elif have wget; then
        DL="wget"
    else
        err "need curl or wget to download"
    fi

    # One deadline, fixed now, bounds the wait for both release assets.
    PUBLISH_DEADLINE=$(($(date +%s) + PUBLISH_WAIT))

    if [ -z "$version" ]; then
        say "resolving latest release..."
        version="$(latest_tag)"
    fi

    archive="${BIN}-${version}-${TARGET}.${EXT}"
    # The release action names the checksum asset by replacing the archive
    # extension with `.sha256` (not appending), e.g. screencomp-v0.1.0-<t>.sha256.
    sumfile="${BIN}-${version}-${TARGET}.sha256"
    base_url="$GITHUB_URL/$REPO/releases/download/${version}"

    tmp="$(mktemp -d 2>/dev/null || mktemp -d -t screencomp)" \
        || err "could not create a temporary directory"
    trap 'rm -rf "$tmp"' EXIT INT TERM

    say "downloading ${archive} (${version})..."
    fetch_asset "release archive ${archive}" "${base_url}/${archive}" "${tmp}/${archive}" \
        "download failed: ${base_url}/${archive}; fix the network or access problem printed above, then rerun"
    fetch_asset "release checksum ${sumfile}" "${base_url}/${sumfile}" "${tmp}/${sumfile}" \
        "checksum download failed: ${base_url}/${sumfile}; fix the network or access problem printed above, then rerun"

    say "verifying checksum..."
    expected="$(awk '{print $1}' "${tmp}/${sumfile}")"
    actual="$(sha256_of "${tmp}/${archive}")"
    [ -n "$expected" ] || err "empty checksum file for ${archive}"
    [ "$expected" = "$actual" ] \
        || err "checksum mismatch for ${archive} (expected ${expected}, got ${actual})"

    mkdir -p "${tmp}/unpack"
    extract "${tmp}/${archive}" "${tmp}/unpack"

    src="${tmp}/unpack/${BIN_FILE}"
    if [ ! -f "$src" ]; then
        # taiki-e/upload-rust-binary-action keeps the binary at the archive
        # root, but fall back to a search so a leading-dir layout still works.
        src="$(find "${tmp}/unpack" -type f -name "$BIN_FILE" -print 2>/dev/null | head -n1)"
        [ -n "$src" ] && [ -f "$src" ] || err "binary '$BIN_FILE' not found in ${archive}"
    fi

    mkdir -p "$bindir" || err "could not create install directory: $bindir"
    dest="${bindir}/${BIN_FILE}"
    if have install; then
        install -m 0755 "$src" "$dest" || err "could not install to $dest"
    else
        cp "$src" "$dest" && chmod 0755 "$dest" || err "could not install to $dest"
    fi

    say "installed ${BIN} ${version} to ${dest}"

    case ":${PATH}:" in
        *":${bindir}:"*) ;;
        *)
            say ""
            say "NOTE: ${bindir} is not on your PATH. Add it to your shell profile:"
            say "  export PATH=\"${bindir}:\$PATH\""
            ;;
    esac
}

main "$@"
