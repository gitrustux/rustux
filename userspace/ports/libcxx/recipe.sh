# The C++ runtime (2026-12-03, W3; docs/CXX.md): LLVM 18.1.8's libc++,
# libc++abi and libunwind (https://github.com/llvm/llvm-project, tag
# llvmorg-18.1.8; Apache-2.0 with LLVM exceptions, LICENSE.TXT). src/ is
# the release's libcxx, libcxxabi, libunwind, runtimes, cmake and the
# parts of llvm their CMake build reads, without tests, benchmarks or
# docs. Sources unchanged.
#
# Built by their own CMake (the runtimes build) with the host's clang for
# the musl interface the C library has (x86_64-unknown-linux-musl,
# LIBCXX_HAS_MUSL_LIBC), static only, threads, exceptions with libunwind
# (found through dl_iterate_phdr and PT_GNU_EH_FRAME), into the sysroot:
# include/c++/v1, lib/libc++.a (with libc++abi in it), lib/libc++abi.a,
# lib/libunwind.a. Then the C++ programs of userspace/cxx with tools/rx-c++
# into userspace/bin (the boot image: cxxtest).
#
# libc++ N needs clang N or N-1: with the host's clang 18, LLVM 18.
RES=$(clang -print-resource-dir)
F="--target=x86_64-unknown-linux-musl -nostdinc -isystem $RES/include -isystem $U/libc/include -isystem $SYSROOT/include"
F+=" -D__rustux__ -fno-pic -fno-pie -fno-stack-protector"
B="$OBJ/build"
mkdir -p "$OBJ"
if [ ! -f "$B/build.ninja" ] || [ ./recipe.sh -nt "$B/build.ninja" ]; then
    rm -rf "$B"
    T=x86_64-unknown-linux-musl
    cmake -G Ninja -S src/runtimes -B "$B" -DCMAKE_BUILD_TYPE=Release \
        -DLLVM_ENABLE_RUNTIMES="libcxx;libcxxabi;libunwind" \
        -DCMAKE_C_COMPILER=clang -DCMAKE_CXX_COMPILER=clang++ -DCMAKE_ASM_COMPILER=clang \
        -DCMAKE_C_FLAGS="$F" -DCMAKE_CXX_FLAGS="$F" -DCMAKE_ASM_FLAGS="$F" \
        -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_C_COMPILER_TARGET=$T -DCMAKE_CXX_COMPILER_TARGET=$T -DCMAKE_ASM_COMPILER_TARGET=$T \
        -DCMAKE_TRY_COMPILE_TARGET_TYPE=STATIC_LIBRARY -DCMAKE_INSTALL_PREFIX="$SYSROOT" \
        -DLIBCXX_HAS_MUSL_LIBC=ON -DLIBCXX_CXX_ABI=libcxxabi \
        -DLIBCXX_ENABLE_SHARED=OFF -DLIBCXXABI_ENABLE_SHARED=OFF -DLIBUNWIND_ENABLE_SHARED=OFF \
        -DLIBCXXABI_USE_LLVM_UNWINDER=ON -DLIBCXXABI_ENABLE_STATIC_UNWINDER=ON -DLIBCXX_ENABLE_STATIC_ABI_LIBRARY=ON \
        -DLIBCXX_USE_COMPILER_RT=OFF -DLIBCXXABI_USE_COMPILER_RT=OFF -DLIBUNWIND_USE_COMPILER_RT=OFF \
        -DLIBCXX_INCLUDE_TESTS=OFF -DLIBCXX_INCLUDE_BENCHMARKS=OFF -DLIBCXX_INCLUDE_DOCS=OFF \
        -DLIBCXXABI_INCLUDE_TESTS=OFF -DLIBUNWIND_INCLUDE_TESTS=OFF -DLLVM_INCLUDE_TESTS=OFF \
        -DLIBCXX_ENABLE_TIME_ZONE_DATABASE=OFF -DLIBUNWIND_INCLUDE_DOCS=OFF > "$OBJ/cmake.log" 2>&1 || { tail -20 "$OBJ/cmake.log"; exit 1; }
fi
ninja -C "$B" install > "$OBJ/ninja.log" 2>&1 || { grep -E "error:|FAILED" "$OBJ/ninja.log" | head -20; exit 1; }
echo "built: libc++, libc++abi, libunwind in the sysroot"

# The C++ programs of the boot image
for src in "$U"/cxx/*.cpp; do
    name=$(basename "${src%.cpp}")
    ../tools/rx-c++ -std=c++20 -O2 -Wall "$src" -o "$U/bin/$name"
    strip "$U/bin/$name"
    echo "built: bin/$name"
done
