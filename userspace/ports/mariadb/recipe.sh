# MariaDB 12.3.4 (https://mariadb.org, GPL 2; 2026-12-09, SV3: the
# mariadb server package, docs/SERVER.md): mariadbd, built with its own
# CMake by tools/rx-clang and rx-c++, and the files it reads (its error
# messages, character sets, the SQL that makes its system tables). Not in
# git (100 MB): the source is downloaded, its SHA-256 checked, unchanged:
#   $RX_MARIADB_TARBALL, else build/src/mariadb-12.3.4.tar.gz, else
#   /var/www/rustux.com/step/src/mariadb-12.3.4.tar.gz, else
#   https://archive.mariadb.org/mariadb-12.3.4/source/mariadb-12.3.4.tar.gz
# fmt 12.2.0's headers (MariaDB's own choice, from GitHub, checked too).
# Not built: the storage engines that need what Rustux has not (RocksDB,
# ColumnStore, Mroonga, Spider, CONNECT, DuckDB), Galera, the plugins as
# separate files (no dlopen), PAM and GSSAPI; built in: InnoDB, Aria,
# MyISAM, archive, blackhole, partitioning, sequences; TLS by wolfSSL
# (bundled, built without its Intel assembly, which needs SSSE3 and AES-NI
# that QEMU's default processor lacks). The mariadb client and
# mariadb-dump (UX1): libmariadb built without TLS of its own (its
# connections are this computer's: the Unix socket, 127.0.0.1), its
# hashes from the same wolfSSL (client-without-tls.patch).
#
# Its tools that run during the build (comp_err, gen_lex_hash...) are built
# for the build machine first (build/mariadb-host), as MariaDB's
# cross-compiling asks (IMPORT_EXECUTABLES).
V=12.3.4
SHA=75aae4d48df905734e24a85b955bbcdc43f4b122b450bc4ad2bc92f5d1ac578d
FMT_SHA=a2f4a8d51178f954e4c339007f77edd76ba0cb2e36f87a48e5a5403d9be5878f
D=$U/build/src
mkdir -p "$D"
T=${RX_MARIADB_TARBALL:-}
for c in "$D/mariadb-$V.tar.gz" /var/www/rustux.com/step/src/mariadb-$V.tar.gz; do
    [ -z "$T" ] && [ -f "$c" ] && T=$c
done
if [ -z "$T" ]; then
    T=$D/mariadb-$V.tar.gz
    curl -fsSL -o "$T.part" "https://archive.mariadb.org/mariadb-$V/source/mariadb-$V.tar.gz" && mv "$T.part" "$T" || { echo "mariadb: could not download the source (RX_MARIADB_TARBALL=FILE)"; exit 1; }
fi
[ "$(sha256sum "$T" | cut -d' ' -f1)" = "$SHA" ] || { echo "mariadb: $T is not MariaDB $V's source (SHA-256)"; exit 1; }
F=$D/fmt-12.2.0.zip
[ -f "$F" ] || curl -fsSL -o "$F" https://github.com/fmtlib/fmt/releases/download/12.2.0/fmt-12.2.0.zip || { echo "mariadb: could not download fmt"; exit 1; }
[ "$(sha256sum "$F" | cut -d' ' -f1)" = "$FMT_SHA" ] || { echo "mariadb: $F is not fmt 12.2.0 (SHA-256)"; exit 1; }

S=$OBJ/src
if [ ! -f "$S/.unpacked" ]; then
    rm -rf "$S" "$OBJ/fmt"
    mkdir -p "$S" "$OBJ/fmt"
    tar -xzf "$T" -C "$S" --strip-components=1 --exclude='*/storage/rocksdb' --exclude='*/storage/columnstore' \
        --exclude='*/storage/mroonga' --exclude='*/storage/spider' --exclude='*/storage/connect' --exclude='*/storage/duckdb'
    (cd "$OBJ/fmt" && unzip -q "$F")
    touch "$S/.unpacked"
fi
if [ ! -f "$S/.client-patched" ]; then
    (cd "$S" && patch -p1 -s < "$U/ports/mariadb/client-without-tls.patch") || { echo "mariadb: the client patch does not apply"; exit 1; }
    touch "$S/.client-patched"
fi
FMT=$OBJ/fmt/fmt-12.2.0/include
NO="-DPLUGIN_AUDIT_NULL=NO -DPLUGIN_AUTH_GSSAPI=NO -DPLUGIN_AUTH_GSSAPI_CLIENT=NO -DPLUGIN_AUTH_PAM=NO -DPLUGIN_AUTH_TEST_PLUGIN=NO -DPLUGIN_AWS_KEY_MANAGEMENT=NO -DPLUGIN_COLUMNSTORE=NO -DPLUGIN_CONNECT=NO -DPLUGIN_CRACKLIB_PASSWORD_CHECK=NO -DPLUGIN_DAEMON_EXAMPLE=NO -DPLUGIN_DEBUG_KEY_MANAGEMENT=NO -DPLUGIN_DIALOG_EXAMPLES=NO -DPLUGIN_DUCKDB=NO -DPLUGIN_EXAMPLE=NO -DPLUGIN_EXAMPLE_KEY_MANAGEMENT=NO -DPLUGIN_FEDERATED=NO -DPLUGIN_FEDERATEDX=NO -DPLUGIN_FEEDBACK=NO -DPLUGIN_FILE_KEY_MANAGEMENT=NO -DPLUGIN_FTEXAMPLE=NO -DPLUGIN_FUNC_TEST=NO -DPLUGIN_HANDLERSOCKET=NO -DPLUGIN_HASHICORP_KEY_MANAGEMENT=NO -DPLUGIN_LOCALES=NO -DPLUGIN_METADATA_LOCK_INFO=NO -DPLUGIN_MROONGA=NO -DPLUGIN_OQGRAPH=NO -DPLUGIN_PASSWORD_REUSE_CHECK=NO -DPLUGIN_PERFSCHEMA=NO -DPLUGIN_PLUGIN_NAME_ASCII=NO -DPLUGIN_PLUGIN_NAME_NON_ASCII=NO -DPLUGIN_PROVIDER_LZMA=NO -DPLUGIN_PROVIDER_LZO=NO -DPLUGIN_PROVIDER_SNAPPY=NO -DPLUGIN_QA_AUTH_CLIENT=NO -DPLUGIN_QA_AUTH_INTERFACE=NO -DPLUGIN_QA_AUTH_SERVER=NO -DPLUGIN_QUERY_CACHE_INFO=NO -DPLUGIN_QUERY_RESPONSE_TIME=NO -DPLUGIN_ROCKSDB=NO -DPLUGIN_SERVER_AUDIT=NO -DPLUGIN_SIMPLE_PASSWORD_CHECK=NO -DPLUGIN_SPHINX=NO -DPLUGIN_SPIDER=NO -DPLUGIN_SQL_ERRLOG=NO -DPLUGIN_TEST_SQL_DISCOVERY=NO -DPLUGIN_TEST_SQL_SERVICE=NO -DPLUGIN_TEST_VERSIONING=NO -DPLUGIN_TYPE_MYSQL_JSON=NO -DPLUGIN_TYPE_MYSQL_TIMESTAMP=NO -DPLUGIN_TYPE_TEST=NO -DPLUGIN_VIDEX=NO "
COMMON="-DCMAKE_BUILD_TYPE=Release -DWITH_UNIT_TESTS=OFF -DWITH_WSREP=OFF -DWITH_EMBEDDED_SERVER=OFF \
    -DWITH_LIBFMT=system -DHAVE_SYSTEM_LIBFMT=1 -DLIBFMT_INCLUDE_DIR=$FMT -DCMAKE_DISABLE_FIND_PACKAGE_OpenSSL=ON \
    -DCONC_WITH_SSL=OPENSSL -DCMAKE_DISABLE_FIND_PACKAGE_GnuTLS=ON $NO"
# (CONC_WITH_SSL: the client library's TLS. With the bundled wolfSSL,
# MariaDB picks GnuTLS for it, found on the build machine: the Rustux build
# then compiled against the build machine's /usr/include, which fails
# (2026-12-24, the build from the published sources in Docker), and the
# build machine needed libgnutls28-dev. OPENSSL is wolfSSL's OpenSSL
# layer, which client-without-tls.patch expects.)

# 1. The build machine's tools
H=$U/build/mariadb-host
mkdir -p "$H"
(cd "$H" && cmake "$S" $COMMON > cmake.log 2>&1 && make -s -j"$JOBS" import_executables > make.log 2>&1) || { for l in "$H/cmake.log" "$H/make.log"; do [ -f "$l" ] && tail -n 20 "$l"; done; exit 1; }

# 2. mariadbd for Rustux. MYSQL_UNIX_ADDR: the socket the clients use
# when no settings name one, as my.cnf's; the published 12.3.4-4 has it,
# from a CMake cache: the recipe did not say so until 2026-12-24, and
# without it the client looked for /tmp/mysql.sock. Headers and libraries
# are looked for in the sysroot alone (CMAKE_FIND_ROOT_PATH): before
# 2026-12-24 PCRE2's header, zstd, bzip2 and lzma were found in the build
# machine's /usr/include, and that path, ahead of the C library's, broke
# the build in a clean Ubuntu. HAVE___UINT128_T: wolfSSL's big numbers in
# 64-bit words (sp_c64.c). MariaDB's bundled build never says the compiler
# has a 128-bit integer, so they were in 32-bit words (sp_c32.c), and the
# TLS key MariaDB makes on its first start (2048-bit RSA, a random search
# for primes) took minutes in QEMU: in run-server-test it was not ready in
# the test's two minutes, 3 starts of 5, the main thread found in
# sp_2048_* (2026-12-24, QEMU's monitor while it ran). With it, ready in
# time 3 of 3.
B=$OBJ/rx
mkdir -p "$B"
TOOLS=$(cd "$U/ports/tools" && pwd)
(
    cd "$B"
    PKG_CONFIG_LIBDIR="$SYSROOT/lib/pkgconfig" PKG_CONFIG_PATH= cmake "$S" $COMMON \
        -DCMAKE_SYSTEM_NAME=Linux -DCMAKE_SYSTEM_PROCESSOR=x86_64 -DCMAKE_C_COMPILER="$TOOLS/rx-clang" -DCMAKE_CXX_COMPILER="$TOOLS/rx-c++" \
        -DCMAKE_FIND_ROOT_PATH="$SYSROOT" -DCMAKE_FIND_ROOT_PATH_MODE_INCLUDE=ONLY -DCMAKE_FIND_ROOT_PATH_MODE_LIBRARY=ONLY \
        -DCMAKE_FIND_ROOT_PATH_MODE_PACKAGE=ONLY -DCMAKE_FIND_ROOT_PATH_MODE_PROGRAM=NEVER \
        -DIMPORT_EXECUTABLES="$H/import_executables.cmake" -DSTACK_DIRECTION=-1 -DDISABLE_SHARED=ON \
        -DCMAKE_C_FLAGS_RELEASE="-O2 -DNDEBUG" -DCMAKE_CXX_FLAGS_RELEASE="-O2 -DNDEBUG" \
        -DCMAKE_INSTALL_PREFIX=/opt/mariadb -DINSTALL_LAYOUT=STANDALONE -DMYSQL_DATADIR=/var/lib/mysql \
        -DMYSQL_UNIX_ADDR=/run/mysqld/mysqld.sock \
        -DWITH_SSL=bundled -Dhave_C__maes=0 -DWITH_INNODB_PMEM=OFF -DHAVE_LINK_H=0 \
        -DWITH_PCRE=system -DWITH_ZLIB=system -DZLIB_INCLUDE_DIR="$SYSROOT/include" -DZLIB_LIBRARY="$SYSROOT/lib/libz.a" \
        -DWITH_READLINE=ON -DCURSES_LIBRARY="$SYSROOT/lib/libtermcap.a" -DCURSES_INCLUDE_PATH="$SYSROOT/include" \
        -DPLUGIN_ARCHIVE=STATIC -DPLUGIN_BLACKHOLE=STATIC \
        -DRUSTUX_NO_TLS=ON -DOPENSSL_FOUND=TRUE -DOPENSSL_CRYPTO_LIBRARY="$B/extra/wolfssl/libwolfssl.a" \
        -DOPENSSL_SSL_LIBRARY="$B/extra/wolfssl/libwolfssl.a" \
        "-DCMAKE_C_FLAGS=-DWOLFSSL_USER_SETTINGS -DHAVE___UINT128_T -I$B/extra/wolfssl -I$S/extra/wolfssl/wolfssl -I$S/extra/wolfssl/wolfssl/wolfssl" \
        > "$OBJ/configure.log" 2>&1 || { tail -30 "$OBJ/configure.log"; exit 1; }
    { make -s -j"$JOBS" wolfssl && make -s -j"$JOBS" mariadbd mariadb mariadb-dump; } > "$OBJ/make.log" 2>&1 || { grep -E "error|Error" "$OBJ/make.log" | head -20; exit 1; }
)
mkdir -p "$U/server/bin"
strip -o "$U/server/bin/mariadbd" "$B/sql/mariadbd"
strip -o "$U/server/bin/mariadb" "$B/client/mariadb"
strip -o "$U/server/bin/mariadb-dump" "$B/client/mariadb-dump"
# Its files: the package's /opt/mariadb/share
SH=$U/server/mariadb/opt/mariadb/share
rm -rf "$SH/english" "$SH/charsets"
mkdir -p "$SH"
cp -r "$B/sql/share/english" "$S/sql/share/charsets" "$SH/"
{
    echo "create database if not exists mysql;"
    echo "use mysql;"
    echo "SET @auth_root_socket=NULL;"
    cat "$B/scripts/mariadb_system_tables.sql" "$B/scripts/mariadb_performance_tables.sql" "$B/scripts/mariadb_system_tables_data.sql" \
        "$B/scripts/maria_add_gis_sp_bootstrap.sql" "$B/scripts/mariadb_sys_schema.sql"
} > "$SH/mariadb_install.sql"
echo "built: server/bin/mariadbd, mariadb, mariadb-dump, server/mariadb/opt/mariadb/share"
