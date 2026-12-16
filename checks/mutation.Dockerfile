FROM rust:1.100.0-slim-trixie@sha256:6014030547c3168bb80e700b7aaf653fbb92e5ac1e2712c49a1c9ec1beea49d8

COPY target/tool-downloads/*.tar.gz /tmp/
RUN cd /tmp && printf '%s  %s\n' \
    dfe6dc37d0342c891d2829b5a695aa57c2d0edecef7e7d0399a30cc6e206411e cargo-mutants-x86_64-unknown-linux-gnu.tar.gz \
    409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e just-1.59.0-x86_64-unknown-linux-musl.tar.gz \
    | sha256sum --check - \
    && tar -xzf cargo-mutants-x86_64-unknown-linux-gnu.tar.gz -C /usr/local/bin cargo-mutants \
    && tar -xzf just-1.59.0-x86_64-unknown-linux-musl.tar.gz -C /usr/local/bin just
RUN apt-get update && apt-get install -y --no-install-recommends \
    at-spi2-core dbus-daemon desktop-file-utils fonts-dejavu-core gtk-update-icon-cache \
    libglib2.0-bin libgtk-3-bin libgtk-4-dev librsvg2-common pkg-config util-linux xauth xdotool xvfb
ARG uid=1000
ENV HOME=/home/tester CARGO_HOME=/home/tester/cargo CARGO_BUILD_JOBS=1
WORKDIR /work
RUN useradd --create-home --uid "$uid" tester && chown tester /work
USER tester
COPY --chown=tester Cargo.toml Cargo.lock ./
COPY --chown=tester tools/xtask/Cargo.toml tools/xtask/
RUN mkdir -p src tools/xtask/src && touch src/main.rs src/lib.rs tools/xtask/src/main.rs && cargo fetch --locked
ENV CARGO_NET_OFFLINE=true GDK_BACKEND=x11 GSK_RENDERER=cairo GSETTINGS_BACKEND=memory GIO_USE_VFS=local
COPY --chown=tester src/ src/
COPY --chown=tester tests/ tests/
COPY --chown=tester tools/xtask/src/ tools/xtask/src/
COPY --chown=tester tools/xtask/tests/ tools/xtask/tests/
COPY --chown=tester data/ data/
COPY --chown=tester justfile ./
