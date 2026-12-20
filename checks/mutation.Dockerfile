FROM rust:1.100.1-slim-trixie@sha256:bdf548b9314415469f081d13981d641e7720fb716ca288af2006993cdf8fd819

ARG mutants_archive
ARG just_archive
COPY ${mutants_archive} /tmp/mutants.tar.gz
COPY ${just_archive} /tmp/just.tar.gz
ARG mutants_sha256
ARG just_sha256
RUN cd /tmp && printf '%s  %s\n' \
    "$mutants_sha256" mutants.tar.gz "$just_sha256" just.tar.gz \
    | sha256sum --check - \
    && tar -xzf mutants.tar.gz -C /usr/local/bin cargo-mutants \
    && tar -xzf just.tar.gz -C /usr/local/bin just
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
