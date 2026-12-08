#!/bin/bash
# Linker for Rust programs on Rustux. rustc links for
# x86_64-unknown-linux-musl; this passes its arguments on to ld with musl's
# start files and libraries replaced by the Rustux C library (which
# provides the part of musl's ABI that Rust's std uses; docs/RUST.md).
U=$(cd "$(dirname "$0")/.." && pwd)
args=()
cxx=()
for a in "$@"; do
    case "$a" in
    # C++ (2026-12-07: SpiderMonkey through mozjs_sys): LLVM's libc++ from
    # the libcxx port, its ABI library and unwinder ahead of libgcc's
    -lstdc++|-lc++|-lc++abi)
        cxx=("$U/build/sysroot/lib/libc++.a" "$U/build/sysroot/lib/libc++abi.a" "$U/build/sysroot/lib/libunwind.a")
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
exec ${LD:-ld} -static -nostdlib -z noseparate-code --build-id=none -T "$U/libc/rustux.ld" \
    "$U/build/libc/crt0.o" -L"$U/build/sysroot/lib" "${args[@]}" \
    --start-group "${cxx[@]}" "$U/build/libc.a" "$(${CC:-gcc} -print-file-name=libgcc_eh.a)" "$(${CC:-gcc} -print-libgcc-file-name)" --end-group
