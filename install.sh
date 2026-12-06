#!/bin/sh
# Installs xagy into ~/.local/bin on Linux and macOS.
#   ./install.sh               from a clone: builds it
#   curl -fsSL https://raw.githubusercontent.com/Auvryy/xagy/main/install.sh | sh
# Set XAGY_BIN_DIR to install somewhere else.
set -eu

repo="Auvryy/xagy"
bin_dir="${XAGY_BIN_DIR:-$HOME/.local/bin}"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

say() { printf '%s\n' "$*"; }
fail() { printf '\n%s\n' "$*" >&2; exit 1; }

put_in_place() {
    mkdir -p "$bin_dir"
    # Copy next to it first, so a running xagy is not disturbed
    cp "$1" "$bin_dir/.xagy.new"
    chmod 755 "$bin_dir/.xagy.new"
    mv -f "$bin_dir/.xagy.new" "$bin_dir/xagy"
}

need_cargo() {
    if ! command -v cargo >/dev/null 2>&1 && [ -x "$HOME/.cargo/bin/cargo" ]; then
        PATH="$HOME/.cargo/bin:$PATH"
    fi
    command -v cargo >/dev/null 2>&1 || fail "Building xagy needs Rust. Install it, then run this again:
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh"
    command -v cc >/dev/null 2>&1 || fail "Building xagy needs a C compiler. Install one, then run this again:
  Debian, Ubuntu:  sudo apt install build-essential
  Fedora:          sudo dnf install gcc
  Arch:            sudo pacman -S base-devel
  macOS:           xcode-select --install"
}

build() {
    need_cargo
    say "Building xagy. This takes a few minutes."
    cargo build --release --locked --manifest-path "$1/Cargo.toml" --target-dir "$1/target"
    put_in_place "$1/target/release/xagy"
}

download() {
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) name="xagy-linux-x86_64" ;;
        Linux-aarch64 | Linux-arm64) name="xagy-linux-aarch64" ;;
        Darwin-arm64) name="xagy-macos-aarch64" ;;
        Darwin-x86_64) name="xagy-macos-x86_64" ;;
        *) return 1 ;;
    esac
    url="https://github.com/$repo/releases/latest/download/$name.tar.gz"
    curl -fsSL "$url" -o "$tmp/$name.tar.gz" 2>/dev/null || return 1
    curl -fsSL "$url.sha256" -o "$tmp/$name.tar.gz.sha256" || fail "The checksum is missing. Nothing was installed."
    say "Checking the download"
    if command -v sha256sum >/dev/null 2>&1; then
        (cd "$tmp" && sha256sum -c "$name.tar.gz.sha256" >/dev/null) || fail "The download is damaged. Nothing was installed."
    else
        (cd "$tmp" && shasum -a 256 -c "$name.tar.gz.sha256" >/dev/null) || fail "The download is damaged. Nothing was installed."
    fi
    tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
    put_in_place "$tmp/xagy"
}

main() {
    here=""
    if [ -f "$0" ]; then
        here="$(cd "$(dirname "$0")" && pwd)"
    fi
    if [ -n "$here" ] && [ -f "$here/Cargo.toml" ]; then
        build "$here"
        if [ -f "$here/assets/icon.png" ]; then
            icon_dir="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/128x128/apps"
            mkdir -p "$icon_dir" 2>/dev/null || true
            cp "$here/assets/icon.png" "$icon_dir/xagy.png" 2>/dev/null || true
        fi
    elif ! download; then
        say "There is no ready-made xagy for this system, so it has to be built."
        need_cargo
        command -v git >/dev/null 2>&1 || fail "Install git, then run this again."
        git clone --depth 1 "https://github.com/$repo" "$tmp/src"
        build "$tmp/src"
    fi

    say ""
    say "Installed $("$bin_dir/xagy" --version) in $bin_dir"
    case ":$PATH:" in
        *":$bin_dir:"*) ;;
        *)
            say ""
            say "$bin_dir is not on your PATH yet. Run this, then open a new terminal:"
            case "${SHELL:-}" in
                */fish) say "  fish_add_path $bin_dir" ;;
                */zsh) say "  echo 'export PATH=\"$bin_dir:\$PATH\"' >> ~/.zshrc" ;;
                *) say "  echo 'export PATH=\"$bin_dir:\$PATH\"' >> ~/.bashrc" ;;
            esac
            ;;
    esac
    if ! command -v agy >/dev/null 2>&1 && [ ! -x "$HOME/.local/bin/agy" ]; then
        say ""
        say "xagy needs agy, which is not installed yet:"
        say "  curl -fsSL https://antigravity.google/cli/install.sh | bash"
    fi
    say ""
    say "Start it with: xagy"
}

# At the end, so a download that stops halfway runs nothing
main
