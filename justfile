app := "local.keyboardpair.KeyboardPairing"
bin := env("HOME") / ".local/bin"
data := env("XDG_DATA_HOME", env("HOME") / ".local/share")
xtask := "tools/xtask/Cargo.toml"

default:
    @just --list

check: _lint test audit

_lint:
    just --unstable --fmt --check
    cargo fmt --check
    cargo fmt --manifest-path {{ xtask }} --check
    cargo check --locked --all-targets
    cargo check --manifest-path {{ xtask }} --locked --all-targets
    cargo clippy --locked --all-targets -- -D warnings
    cargo clippy --manifest-path {{ xtask }} --locked --all-targets -- -D warnings
    mise x -- cargo-machete

test:
    cargo test --manifest-path {{ xtask }} --locked
    dbus-run-session -- xvfb-run -a env GDK_BACKEND=x11 GSK_RENDERER=cairo GSETTINGS_BACKEND=memory cargo test --locked

audit:
    gitleaks git --redact --no-banner
    cargo audit --db target/advisory-db
    cargo audit --db target/advisory-db --no-fetch --file tools/xtask/Cargo.lock

_mutation-image:
    mkdir -p target/tool-downloads
    gh release download v27.1.0 --repo sourcefrog/cargo-mutants --pattern cargo-mutants-x86_64-unknown-linux-gnu.tar.gz --dir target/tool-downloads --skip-existing
    gh release download 1.59.0 --repo casey/just --pattern just-1.59.0-x86_64-unknown-linux-musl.tar.gz --dir target/tool-downloads --skip-existing
    docker build --build-arg "uid=$(id -u)" --iidfile target/mutation-image --file checks/mutation.Dockerfile .

bounded := "docker run --rm --init --pull=never --network none --cap-drop=ALL --security-opt=no-new-privileges --cpus 2 --memory 2048m --memory-swap 2048m --pids-limit 256 --entrypoint /usr/bin/timeout"

mutation-list: _mutation-image
    {{ bounded }} "$(head -1 target/mutation-image)" --kill-after=1s 900s cargo mutants --list --no-shuffle

mutations: _mutation-image
    cargo run --quiet --locked --manifest-path {{ xtask }} -- mutations

_mutation-inventory image:
    {{ bounded }} {{ quote(image) }} --kill-after=1s 900s cargo mutants --list --json --no-shuffle

_mutation-slice image index count run:
    {{ bounded }} --mount "type=bind,src=$PWD/target/mutation,dst=/work/target" {{ quote(image) }} --kill-after=1s 900s just _mutate-copy {{ quote(index) }} {{ quote(count) }} {{ quote(run) }}

_mutate-copy index count run:
    test -f /.dockerenv && test "$PWD" = /work
    cargo clean --package keyboard-pair
    dbus-run-session -- xvfb-run -a cargo mutants --in-place --no-shuffle --timeout 60 --build-timeout 420 --cargo-arg=--locked --shard {{ quote(index + "/" + count) }} --output {{ quote("target/results/" + run + "/" + index + "-" + count) }} --caught --unviable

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
