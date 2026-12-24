# rustica-source-build: the machine a build from the published sources
# runs in (2026-12-24, the owner; scripts/source-build/run.sh builds it and
# runs it with no network). The tools only: Ubuntu 24.04, as the
# development machine, its packages from Ubuntu, Rust from rustup (the
# toolchain rust-toolchain.toml names, given as build arguments by run.sh
# from the tarball). Nothing of Rustica's or of its third-party sources is
# in it: they come in, read only, when it runs.
FROM ubuntu:24.04
ENV DEBIAN_FRONTEND=noninteractive
# (no re2c: PHP's parser should be in the sources, and its absence shows;
# libgnutls28-dev: MariaDB's host step)
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential cmake ninja-build bison flex gperf pkg-config patch file \
        python3 xz-utils zstd unzip zip curl ca-certificates git \
        mtools dosfstools nasm \
        clang lld llvm clang-19 lld-19 llvm-19 libclang-19-dev \
        libgcc-13-dev-arm64-cross libgcc-13-dev-riscv64-cross \
        libgnutls28-dev libssl-dev zlib1g-dev libncurses-dev \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH LIBCLANG_PATH=/usr/lib/llvm-19/lib
ARG RUST_CHANNEL
ARG RUST_TARGETS
RUN test -n "$RUST_CHANNEL" \
    && curl -sSf https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --profile minimal \
        --default-toolchain "$RUST_CHANNEL" --component rust-src --no-modify-path \
    && for t in $RUST_TARGETS; do CARGO_HOME=/opt/cargo rustup target add --toolchain "$RUST_CHANNEL" "$t"; done \
    && rustc -V
WORKDIR /work
