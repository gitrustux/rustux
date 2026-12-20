#!/bin/bash
# Linker for Rust programs on Rustux. rustc links for
# x86_64-unknown-linux-musl; this passes its arguments on to ld with musl's
# start files and libraries replaced by the Rustux C library (which
# provides the part of musl's ABI that Rust's std uses; docs/RUST.md).
U=$(cd "$(dirname "$0")/.." && pwd)
# ARCH=aarch64 or riscv64 (build-rust.sh sets it): ld.lld, that
# architecture's C library and the cross libgcc
case ${ARCH:-x86_64} in
aarch64)
    L=$U/build/aarch64
    LINK=${LD:-ld.lld}
    G=$(ls -d /usr/lib/gcc-cross/aarch64-linux-gnu/* 2>/dev/null | sort -V | tail -1)
    LIBGCC_EH=$G/libgcc_eh.a LIBGCC=$G/libgcc.a
    ;;
riscv64)
    L=$U/build/riscv64
    LINK=${LD:-ld.lld}
    G=$(ls -d /usr/lib/gcc-cross/riscv64-linux-gnu/* 2>/dev/null | sort -V | tail -1)
    LIBGCC_EH=$G/libgcc_eh.a LIBGCC=$G/libgcc.a
    # (lld finds the relro sections "not contiguous" for some riscv64
    # programs (coreutils) though the map shows them in a row, cause not
    # found; nothing on Rustux reads PT_GNU_RELRO: the kernel loads the
    # PT_LOAD segments alone and there is no dynamic loader). After
    # rustc's arguments: its -z relro would win
    EXTRA_LD=(-z norelro)
    ;;
*)
    L=$U/build
    LINK=${LD:-ld}
    LIBGCC_EH=$(${CC:-gcc} -print-file-name=libgcc_eh.a) LIBGCC=$(${CC:-gcc} -print-libgcc-file-name)
    ;;
esac
args=()
cxx=()
[ -n "${EXTRA_LD+x}" ] || EXTRA_LD=()
for a in "$@"; do
    case "$a" in
    # C++ (2026-12-07: SpiderMonkey through mozjs_sys): LLVM's libc++ from
    # the libcxx port, its ABI library and unwinder ahead of libgcc's
    -lstdc++|-lc++|-lc++abi)
        cxx=("$L/sysroot/lib/libc++.a" "$L/sysroot/lib/libc++abi.a" "$L/sysroot/lib/libunwind.a")
        continue ;;
    esac
    case "$(basename -- "$a")" in
        crt1.o|crti.o|crtbegin.o|crtend.o|crtn.o|rcrt1.o|Scrt1.o|crtbeginS.o|crtendS.o) ;;
        -lc|-lunwind|-lgcc_s|-lutil|-lrt|-lpthread|-lm|-ldl) ;;
        -pie|-static-pie|--no-dynamic-linker|--eh-frame-hdr) ;;
        *) args+=("$a") ;;
    esac
done
# (C++ unwinds through the frame table: libunwind finds it by its header)
[ ${#cxx[@]} -gt 0 ] && args+=(--eh-frame-hdr)
# (-lz and the like: the ports' libraries in the sysroot, 2026-12-07)
exec $LINK -static -nostdlib -z noseparate-code --build-id=none -T "$U/libc/rustux.ld" \
    "$L/libc/crt0.o" -L"$L/sysroot/lib" "${args[@]}" "${EXTRA_LD[@]}" \
    --start-group "${cxx[@]}" "$L/libc.a" "$LIBGCC_EH" "$LIBGCC" --end-group
