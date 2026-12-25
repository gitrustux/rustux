# PHP 8.5.13 (https://github.com/php/php-src, tag php-8.5.13; PHP License
# 3.01, src/LICENSE): php (the command) and php-cgi (FastCGI, behind nginx),
# 2026-12-03 (the server stack, docs/SERVER.md). src/ is the tag trimmed to
# what this build uses (the engine, main, the cli and cgi programs, the
# extensions below; no tests or other platforms), with what its
# buildconf, bison and re2c made (configure, the parsers and scanners), so
# the build needs neither (ext/pdo_mysql/mysql_sql_parser.c only since
# 2026-12-24: re2c 3.1, --no-generation-date, as configure gives it and
# as the tree's others were made; missing, a build from the published
# sources stopped). Sources unchanged. Built by its own configure
# and Makefile with tools/rx-cc, in a copy of src/ under build/.
#
# Extensions: the core ones (standard, date, hash, json, random,
# reflection, spl, pcre, uri with lexbor, opcache without its JIT) and
# bcmath, calendar, ctype, curl (the curl port: HTTPS over mbedTLS), filter,
# iconv, mbstring (without mbregex), pdo, pdo_sqlite and sqlite3 (the
# sqlite port), session, tokenizer, zlib. PCRE2 is the pcre2 port's (no
# JIT: Rustux's mmap gives no executable memory). Not yet: fileinfo (its
# magic database is 20 MB), openssl (no OpenSSL port: mbedTLS), dom, xml and
# simplexml (no libxml2), intl, gd.
# mysqli and pdo_mysql (2026-12-09, SV3) through mysqlnd, PHP's own MySQL
# protocol client (no client library needed), for the mariadb package:
# its socket /run/mysqld/mysqld.sock.
# php-cgi keeps PHP_FCGI_CHILDREN children answering requests (fork).
B="$OBJ/tree"
rm -rf "$B"
mkdir -p "$B"
cp -a src/. "$B/"
../tools/make-pc.sh >/dev/null
(
    cd "$B"
    PKG_CONFIG_LIBDIR="$SYSROOT/lib/pkgconfig" PKG_CONFIG_PATH= CC="$(cd "$U/ports/tools" && pwd)/rx-cc" CFLAGS="-O2" \
    ./configure --host=x86_64-rustux-none --build=x86_64-pc-linux-gnu \
        --prefix=/opt/php --sysconfdir=/etc/php --with-config-file-path=/etc/php --with-config-file-scan-dir=/etc/php/conf.d \
        --disable-all --enable-cli --enable-cgi --disable-phpdbg --disable-fpm --without-valgrind --without-pear \
        --disable-shared --enable-static --disable-opcache-jit --without-pcre-jit --with-external-pcre --disable-gcc-global-regs \
        --enable-ctype --enable-tokenizer --enable-session --enable-filter --enable-pdo --with-pdo-sqlite --with-sqlite3 \
        --with-zlib --enable-mbstring --disable-mbregex --with-iconv --enable-bcmath --enable-calendar --with-curl \
        --enable-mysqlnd --with-mysqli=mysqlnd --with-pdo-mysql=mysqlnd --with-mysql-sock=/run/mysqld/mysqld.sock \
        > "$OBJ/configure.log" 2>&1 || { tail -20 "$OBJ/configure.log"; exit 1; }
    make -s -j"$JOBS" > "$OBJ/make.log" 2>&1 || { grep -E "error|Error|No rule" "$OBJ/make.log" | head -20; exit 1; }
)
mkdir -p "$U/server/bin"
# without the symbols (12 MB each)
strip -o "$U/server/bin/php" "$B/sapi/cli/php"
strip -o "$U/server/bin/php-cgi" "$B/sapi/cgi/php-cgi"
echo "built: server/bin/php, php-cgi"
