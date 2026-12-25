app := "local.keyboardpair.KeyboardPairing"
bin := env("HOME") / ".local/bin"
data := env("XDG_DATA_HOME", env("HOME") / ".local/share")

default:
    @just --list

[linux]
check: check-workflows _lint test audit

[macos]
check: check-workflows _lint-tools audit
    cargo clippy --locked --package xtask --all-targets --all-features -- -D warnings
    cargo test --locked --package xtask

check-bluez:
    cargo run --quiet --locked --package xtask -- check-bluez

check-workflows directory=".github/workflows":
    mise x -- actionlint {{ quote(directory) }}/*.y*ml
    mise x -- zizmor --offline --pedantic --strict-collection --no-config {{ quote(directory) }}/*.y*ml

_lint: _lint-tools
    cargo check --workspace --locked --all-targets --all-features
    cargo clippy --workspace --locked --all-targets --all-features -- -D warnings

_lint-tools:
    mise x -- just --unstable --fmt --check
    cargo fmt --all --check
    cargo test --locked --package xtask --features workflow-tests --test command workflows::
    mise x -- cargo-machete

test:
    dbus-run-session -- xvfb-run -a env GDK_BACKEND=x11 GSK_RENDERER=cairo GSETTINGS_BACKEND=memory cargo test --workspace --locked

audit:
    gitleaks git --redact --no-banner
    cargo audit --db target/advisory-db
    just audit-snapshot

audit-snapshot:
    cargo run --quiet --locked --package xtask -- audit-snapshot

mutants_repo := "sourcefrog/cargo-mutants"
mutants_tag := "v27.1.0"
mutants_sha256 := "dfe6dc37d0342c891d2829b5a695aa57c2d0edecef7e7d0399a30cc6e206411e"
mutants_archive := "target/tool-downloads/cargo-mutants-" + mutants_tag + ".tar.gz"

just_repo := "casey/just"
just_tag := "1.60.0"
just_sha256 := "c8f0c3c43a4ad4061857a491dce23427f2828f24cff2ebb6dd8d8024ba79a131"
just_archive := "target/tool-downloads/just-" + just_tag + "-x86_64-unknown-linux-musl.tar.gz"

_mutation-image:
    mkdir -p target/tool-downloads
    gh release download {{ quote(mutants_tag) }} --repo {{ quote(mutants_repo) }} --pattern cargo-mutants-x86_64-unknown-linux-gnu.tar.gz --output {{ quote(mutants_archive) }} --skip-existing
    gh release download {{ quote(just_tag) }} --repo {{ quote(just_repo) }} --pattern {{ quote(file_name(just_archive)) }} --output {{ quote(just_archive) }} --skip-existing
    docker build --build-arg "uid=$(id -u)" --iidfile target/mutation-image \
        --build-arg mutants_archive={{ quote(mutants_archive) }} --build-arg mutants_sha256={{ quote(mutants_sha256) }} \
        --build-arg just_archive={{ quote(just_archive) }} --build-arg just_sha256={{ quote(just_sha256) }} \
        --file checks/mutation.Dockerfile .

bounded := "docker run --rm --init --pull=never --network none --cap-drop=ALL --security-opt=no-new-privileges --cpus 2 --memory 2048m --memory-swap 2048m --pids-limit 256 --entrypoint /usr/bin/timeout"

mutation-list: _mutation-image
    {{ bounded }} "$(head -1 target/mutation-image)" --kill-after=1s 900s cargo mutants --workspace --list --no-shuffle

mutations: _mutation-image
    cargo run --quiet --locked --package xtask -- mutations

_mutation-inventory image:
    {{ bounded }} {{ quote(image) }} --kill-after=1s 900s cargo mutants --workspace --list --json --no-shuffle

_mutation-slice image index count run:
    {{ bounded }} --mount "type=bind,src=$PWD/target/mutation,dst=/work/target" {{ quote(image) }} --kill-after=1s 900s just _mutate-copy {{ quote(index) }} {{ quote(count) }} {{ quote(run) }}

_mutate-copy index count run:
    test -f /.dockerenv && test "$PWD" = /work
    cargo clean --package keyboard-pair --package xtask
    dbus-run-session -- xvfb-run -a cargo mutants --workspace --in-place --no-shuffle --timeout 90 --build-timeout 420 --cargo-arg=--locked --shard {{ quote(index + "/" + count) }} --output {{ quote("target/results/" + run + "/" + index + "-" + count) }} --caught --unviable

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
