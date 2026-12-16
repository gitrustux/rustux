# rustica-builder: the image FoxLabs' builds run in (AI6, LB11 2026-12-16;
# docs/LAB.md "AI6"; labbuildd.py starts a container of it per build, with
# no network). Built by setup.sh as the user labbuild (rootless Docker).
# (trixie: QEMU 10; bookworm's QEMU 7.2 aborts with hw_error on the edu
# device's DMA checks, 2026-12-16 on the server)
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
        qemu-system-x86 ovmf mtools python3 gcc libc6-dev binutils tar gzip curl ca-certificates \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
# the Rust the system itself is built with (userspace/build-rust.sh)
ARG RUST=1.91.0
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain $RUST --component rust-src --no-modify-path
# std for the target, built once (its crates fetched now: builds have no network)
COPY warm /opt/warm
RUN cd /opt/warm && RUSTC_BOOTSTRAP=1 \
    RUSTFLAGS="-C panic=abort -C relocation-model=static -C target-feature=+crt-static -C linker=/sdk/bin/rxld -C linker-flavor=ld -C link-self-contained=no" \
    cargo build --release --target x86_64-unknown-linux-musl -Zbuild-std=std,panic_abort --target-dir /opt/std-target \
    && rm -rf /opt/std-target/x86_64-unknown-linux-musl/release/deps/*warm* /opt/std-target/x86_64-unknown-linux-musl/release/libwarm*
