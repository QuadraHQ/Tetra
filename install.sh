#!/usr/bin/env bash
set -euo pipefail

RELEASES_URL=${TETRA_RELEASES_URL:-https://github.com/QuadraHQ/Tetra/releases}
QUADRA_INSTALLER_URL=${TETRA_QUADRA_INSTALLER_URL:-https://quadrahq.org/install.sh}
ASSET=
BIN_HOME=${XDG_BIN_HOME:-$HOME/.local/bin}
TETRA_PATH=$BIN_HOME/tetra

quadra=ask
shortcut=yes
fresh=no
tag=
work=

usage() {
    cat <<'USAGE'
Tetra installer

  curl -fsSL https://raw.githubusercontent.com/QuadraHQ/Tetra/main/install.sh | bash
  curl -fsSL https://raw.githubusercontent.com/QuadraHQ/Tetra/main/install.sh | bash -s -- [options]

Installs the newest Tetra in ~/.local/bin, then asks whether to install Quadra
as well. Run it again to update.

Options:
  --quadra         install Quadra too, without asking
  --no-quadra      do not install Quadra, without asking
  --no-shortcut    do not add Tetra to your app menu
  --version TAG    install that release, for example v0.4.1
  -h, --help       show this help
USAGE
}

say() { printf '  %s\n' "$*"; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || fail "$1 is needed. Install it with your package manager and run this again."; }
cleanup() { [ -z "$work" ] || rm -rf -- "$work"; }

parse_arguments() {
    while [ $# -gt 0 ]; do
        case $1 in
            --quadra) quadra=yes ;;
            --no-quadra) quadra=no ;;
            --no-shortcut) shortcut=no ;;
            --version)
                [ $# -ge 2 ] || fail "--version needs a release tag."
                [[ $2 =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "'$2' is not a release tag like v0.4.1."
                tag=$2
                shift
                ;;
            -h | --help)
                usage
                exit 0
                ;;
            *) fail "unknown option $1. See --help." ;;
        esac
        shift
    done
}

check_machine() {
    case "$(uname -s) $(uname -m)" in
        "Linux x86_64") ASSET=tetra-x86_64-linux ;;
        "Linux aarch64") ASSET=tetra-aarch64-linux ;;
        *) fail "Tetra only runs on x86_64 and ARM64 Linux, and this is $(uname -sm)." ;;
    esac
    need curl
    need sha256sum
}

download_tetra() {
    local release expected actual
    release=$RELEASES_URL/latest/download
    [ -z "$tag" ] || release=$RELEASES_URL/download/$tag
    say "Downloading Tetra ${tag:-(newest release)}"
    curl -fL --progress-bar -o "$work/tetra" "$release/$ASSET" || fail "could not download Tetra from $release."
    expected=$(curl -fsSL "$release/$ASSET.sha256" | cut -d' ' -f1) || fail "could not download Tetra's checksum."
    actual=$(sha256sum "$work/tetra" | cut -d' ' -f1)
    [ -n "$expected" ] && [ "$actual" = "$expected" ] || fail "Tetra does not match its checksum, so it was not installed."
    chmod 755 "$work/tetra"
}

sdl_command() {
    local command package
    while read -r command package; do
        if command -v "$command" >/dev/null 2>&1; then
            printf 'sudo %s' "$package"
            return
        fi
    done <<'MANAGERS'
pacman pacman -S sdl3
apt-get apt-get install libsdl3-0
dnf dnf install SDL3
zypper zypper install libSDL3-0
xbps-install xbps-install SDL3
MANAGERS
}

install_tetra() {
    local problem='' version='' command
    if ! version=$("$work/tetra" --version 2>"$work/problem"); then
        problem=$(cat "$work/problem")
        [[ $problem == *libSDL3* ]] || fail "Tetra does not start on this computer: $problem"
    fi
    [ -e "$TETRA_PATH" ] || fresh=yes
    mkdir -p "$BIN_HOME"
    install -m 755 "$work/tetra" "$TETRA_PATH.new"
    mv -f -- "$TETRA_PATH.new" "$TETRA_PATH"
    say "Installed ${version:-Tetra} in $TETRA_PATH"
    if [ -n "$problem" ]; then
        command=$(sdl_command)
        say "Tetra needs SDL3 to start. Install it with: ${command:-your package manager}"
    fi
}

add_shortcut() {
    [ "$shortcut" = yes ] && [ "$fresh" = yes ] || return 0
    if "$TETRA_PATH" shortcut >/dev/null 2>&1; then
        say "Added Tetra to your app menu"
    fi
}

wants_quadra() {
    local answer
    case $quadra in
        yes) return 0 ;;
        no) return 1 ;;
    esac
    if ! { : </dev/tty; } 2>/dev/null; then
        say "To install Quadra as well, run this again with --quadra."
        return 1
    fi
    printf '\n  Quadra plays the macOS version of Roblox on Linux.\n  Install Quadra as well? [y/N] ' >/dev/tty
    read -r answer </dev/tty || return 1
    [[ $answer =~ ^[Yy]([Ee][Ss])?$ ]]
}

install_quadra() {
    say "Running Quadra's installer"
    curl -fsSL "$QUADRA_INSTALLER_URL" -o "$work/quadra-install.sh" \
        && bash "$work/quadra-install.sh" \
        || fail "Quadra was not installed, but Tetra was. Try again with: curl -fsSL $QUADRA_INSTALLER_URL | bash"
}

explain_start() {
    case ":$PATH:" in
        *":$BIN_HOME:"*) say "Start Tetra from a terminal with: tetra" ;;
        *) say "Start Tetra from a terminal with: $TETRA_PATH (add $BIN_HOME to your PATH to type just tetra)" ;;
    esac
}

main() {
    parse_arguments "$@"
    check_machine
    trap cleanup EXIT
    work=$(mktemp -d) || fail "could not create a temporary folder."
    download_tetra
    install_tetra
    add_shortcut
    if wants_quadra; then
        install_quadra
    fi
    explain_start
}

main "$@"
exit
