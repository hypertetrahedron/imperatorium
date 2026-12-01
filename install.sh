#!/bin/sh
# Install Imperatorium on Linux or macOS in one line:
#
#   curl -fsSL https://github.com/hypertetrahedron/imperatorium/releases/latest/download/install.sh | sh
#
# Or read it first:  curl -fsSLO <the same URL>, read install.sh, then sh install.sh
#
# Downloads the imperatorium binary for this machine from the release, and
# the Linux builds (x86_64, aarch64) a remote Linux machine runs, checks each
# one's SHA-256 against the release's SHA256SUMS, puts them in ~/.local/bin
# (the Linux ones in targets/<triple>/), and runs `imperatorium install`.
# No root needed. Arguments go on to
# `imperatorium install` (curl ... | sh -s -- --dry-run).
#
#   IMPERATORIUM_VERSION   a specific release, 0.4.0 or v0.4.0 (default: the newest)
#   IMPERATORIUM_CHANNEL   stable (default) or preview
#   IMPERATORIUM_RELEASES  another release folder (a mirror, or a test server)
#
# IMPERATORIUM_RELEASES wins over IMPERATORIUM_VERSION, which wins over
# IMPERATORIUM_CHANNEL.
#
# Everything is inside main(), called on the last line: a download that is
# cut short runs nothing.
set -eu

main() {
    repo="https://github.com/hypertetrahedron/imperatorium/releases"
    channel="${IMPERATORIUM_CHANNEL:-stable}"
    version="${IMPERATORIUM_VERSION:-}"
    if [ -n "${IMPERATORIUM_RELEASES:-}" ]; then
        base="${IMPERATORIUM_RELEASES%/}"
        # The binary is run after a checksum that comes from the same place, so
        # a base that can be altered in transit would hand over the machine:
        # https, or http on this machine (the local server of CI's smoke tests).
        case "$base" in
            https://* | http://127.0.0.1 | http://127.0.0.1[:/]* | http://localhost | http://localhost[:/]* | "http://[::1]" | "http://[::1]"[:/]*) ;;
            *) echo "imperatorium: IMPERATORIUM_RELEASES must be an https:// address (or http:// on this machine), not '$base'. Nothing was downloaded." >&2; exit 1 ;;
        esac
    elif [ -n "$version" ]; then
        base="$repo/download/v${version#v}"
    elif [ "$channel" = "preview" ]; then
        base="$repo/download/preview"
    else
        base="$repo/latest/download"
    fi

    case "$(uname -m)" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) echo "imperatorium: no build for $(uname -m)" >&2; exit 1 ;;
    esac
    case "$(uname -s)" in
        Linux) triple="$arch-unknown-linux-musl" ;;
        Darwin)
            triple="$arch-apple-darwin"
            echo "Imperatorium: warning: macOS builds are experimental. They are built by CI but have not been tested on a Mac." >&2
            ;;
        *) echo "imperatorium: no build for $(uname -s)" >&2; exit 1 ;;
    esac
    file="imperatorium-$triple"

    fetch() {
        if command -v curl >/dev/null 2>&1; then curl -fsSL "$1" -o "$2"
        else wget -qO "$2" "$1"; fi
    }
    sha256() {
        if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
        else shasum -a 256 "$1" | cut -d' ' -f1; fi
    }

    dir="$HOME/.local/bin"
    mkdir -p "$dir"
    tmp="$dir/.imperatorium.download"
    sums="$dir/.imperatorium.SHA256SUMS"
    echo "Imperatorium: reading $base/SHA256SUMS"
    fetch "$base/SHA256SUMS" "$sums"
    sum_of() { grep " $1\$" "$sums" | cut -d' ' -f1 || true; }
    want=$(sum_of "$file")
    if [ -z "$want" ]; then
        rm -f "$sums"
        echo "imperatorium: this release has no build for $triple" >&2
        exit 1
    fi
    # Every file is fetched and checked before any is put in place: one that
    # fails its SHA-256 leaves nothing installed.
    fetched=""
    get() {
        fetch "$base/$1" "$2"
        fetched="$fetched $2"
        got=$(sha256 "$2")
        if [ "$got" != "$3" ]; then
            # shellcheck disable=SC2086
            rm -f $fetched "$sums"
            echo "imperatorium: SHA-256 mismatch for $1: got $got, expected $3. Nothing was installed." >&2
            exit 1
        fi
        echo "   SHA-256 checked: $got"
    }
    echo "Imperatorium: downloading $file"
    get "$file" "$tmp" "$want"

    # The Linux builds a remote machine runs, in targets/<triple>/ beside the
    # binary, where the dispatcher looks for them: a remote Linux host can be
    # added at any time without fetching anything then. On Linux this
    # machine's own is the binary itself.
    hosts=""
    for t in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
        [ "$t" = "$triple" ] && continue
        h="imperatorium-$t"
        hwant=$(sum_of "$h")
        if [ -z "$hwant" ]; then
            echo "Imperatorium: warning: this release has no $t build; \`imperatorium update\` fetches it later" >&2
            continue
        fi
        mkdir -p "$dir/targets/$t"
        echo "Imperatorium: downloading $h (for remote Linux machines)"
        get "$h" "$dir/targets/$t/.imperatorium.download" "$hwant"
        hosts="$hosts $t"
    done
    rm -f "$sums"

    chmod 755 "$tmp"
    mv -f "$tmp" "$dir/imperatorium"
    for t in $hosts; do
        chmod 755 "$dir/targets/$t/.imperatorium.download"
        mv -f "$dir/targets/$t/.imperatorium.download" "$dir/targets/$t/imperatorium"
    done

    # Piped into sh, stdin is this script: the questions are asked on the
    # terminal instead, when there is one.
    if [ -t 0 ]; then
        exec "$dir/imperatorium" install "$@"
    elif (exec < /dev/tty) 2>/dev/null; then
        exec "$dir/imperatorium" install "$@" < /dev/tty
    else
        # No terminal at all (a script, CI): the defaults and the flags decide.
        exec "$dir/imperatorium" install "$@" < /dev/null
    fi
}

main "$@"
