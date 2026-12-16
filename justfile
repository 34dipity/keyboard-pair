app := "local.keyboardpair.KeyboardPairing"
bin := env("HOME") / ".local/bin"
data := env("XDG_DATA_HOME", env("HOME") / ".local/share")

default:
    @just --list

check: _lint test audit

_lint:
    just --unstable --fmt --check
    cargo fmt --check
    cargo check --locked --all-targets
    cargo clippy --locked --all-targets -- -D warnings
    mise x -- cargo-machete

test:
    dbus-run-session -- xvfb-run -a env GDK_BACKEND=x11 GSK_RENDERER=cairo GSETTINGS_BACKEND=memory cargo test --locked

audit:
    gitleaks git --redact --no-banner
    cargo audit --db target/advisory-db

install: _build (_install "target/release/keyboard-pair" bin data)

_build:
    cargo build --release --locked

_launch:
    gtk-launch {{ app }}
    gdbus wait --session --timeout=5 {{ app }}
    timeout 6s xdotool search --onlyvisible --sync --name '^Keyboard Pairing$' getwindowname windowfocus --sync
    xdotool key ctrl+w

_install source bin_path data_path:
    install -Dm755 -- {{ quote(source) }} {{ quote(bin_path / "keyboard-pair") }}
    install -Dm644 -- data/{{ app }}.svg {{ quote(data_path / "icons/hicolor/scalable/apps" / app + ".svg") }}
    desktop-file-install --dir={{ quote(data_path / "applications") }} --set-key=Exec --set-value={{ quote('"' + (bin_path / "keyboard-pair") + '" gui') }} --rebuild-mime-info-cache data/{{ app }}.desktop
    gtk-update-icon-cache --ignore-theme-index --quiet {{ quote(data_path / "icons/hicolor") }}
