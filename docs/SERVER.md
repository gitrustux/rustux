# The server stack

Rustica can serve web sites: **nginx** in front, **PHP** behind it over
FastCGI, **SQLite** for data. Each is a package from Rustica's repository,
installed into `/opt` like anything that is not the system image, with
its settings in `/etc` and a service the service manager runs. Added
2026-12-03 (`CHECKLIST.md`, the server stack); **MariaDB** since
2026-12-09 (SV3, below).

```
sudo rpg install nginx php sqlite3     # the three (each alone works too)
sudo fwctl allow tcp 80 && sudo fwctl save
```

Then `http://THIS-COMPUTER/` shows nginx's welcome page, and `.php` files
put in `/var/www/html` run.

## The packages

| Package | Version | Holds | Service |
|---|---|---|---|
| `sqlite3` | 3.54.1-1 | `/opt/bin/sqlite3` | |
| `nginx` | 1.30.8-2 | `/opt/bin/nginx`, `/etc/nginx/`, the welcome page | `nginx` (a master as root, its workers as `www-data`) |
| `php` | 8.5.13-2 | `/opt/bin/php`, `/opt/bin/php-cgi`, `/etc/php/`, `/etc/nginx/default.d/php.conf` | `php-cgi` (a parent and four children as `www-data`, on 127.0.0.1:9000) |
| `jstest` | 153.8.0-3 | `/opt/bin/jstest`: SpiderMonkey's checks (2026-12-07, W4d; since -2 SpiderMonkey 153.6, the one Servo uses; `BROWSER.md`) | |

`/opt/bin` is on everyone's `PATH` (`/bin:/opt/bin`: logins, services,
`sudo`, the shell's own default), so `sqlite3`, `php` and `nginx` are
found by name.

**Installing** a package starts its service (`svc enable` and `svc
restart`, in its `postinst`); removing it stops it. `php` makes the
`www-data` user (uid 33) the first time and its folders,
`/var/lib/php/sessions` (`www-data`'s, mode 0700) and `/var/log/php`.
`nginx` makes `www-data` too if it is missing (its workers run as it),
`/var/log/nginx`, `/var/lib/nginx` (its temporary files, `www-data`'s), and
`/var/www/html/index.html` if the site has no index yet. Installed into
another root (`rpg --root`, as the installer does) nothing is started.

**The firewall** lets no new connections in but SSH's and pings
(`NETWORK.md`); a web server's port is opened by its administrator,
`fwctl allow tcp 80` (and `443` with TLS), `fwctl save` to keep it. The
packages do not open it themselves.

## nginx

`/etc/nginx/nginx.conf` (a configuration file: a changed one is kept on
upgrades, the package's beside it as `.rpg-new`):

- a master process in the foreground (`daemon off;`: the service manager
  runs it, `svc start|stop|restart nginx`, its output in `logs -t nginx`)
  and a worker per processor (`worker_processes auto;`, since `fork`,
  SV2), which serve the requests as `www-data` (`user www-data;`); a worker
  that ends is replaced by the master;
- events by `poll`; `sendfile off`;
- logs in `/var/log/nginx/access.log` and `error.log`;
- gzip for text; the default site on port 80, IPv6 and IPv4 on one socket
  (`listen [::]:80 ipv6only=off`: Rustux's `[::]` sockets take both and
  have no `IPV6_V6ONLY` yet), serving `/var/www/html`;
- **sites**: a file per site in `/etc/nginx/conf.d/*.conf` (each a
  `server { ... }` with its own `server_name`);
- **additions to the default site**: `/etc/nginx/default.d/*.conf`, read
  inside its `server` block. The php package puts `php.conf` there (`.php`
  files to php-cgi); `location /files/ { autoindex on; }` in a file there
  lists a folder.

FoxDen > Server (FoxDen step FD8) lists these packages and the bundle
**`web-server`** (nginx, php and sqlite3 together): installing, starting
and stopping their services, opening port 80 in the firewall, the site
and its folder; from the command line `sudo rpg install web-server` and
`sudo rpg service open-ports web-server` (`rpg service start|stop|restart|
status NAME` too).

`nginx -t` checks the configuration; **`svc reload nginx`** (or `nginx -s
reload`) applies it without stopping the site: SIGHUP to the master,
which reads the configuration again, starts new workers and lets the old
ones finish their requests (since 2026-12-08, SV2b: signals; the unit's
`reload_signal=HUP`). `svc stop nginx` sends TERM first (nginx's quick
shutdown; ended after 10 s if it is still there).

Built in: HTTP/1.1, static files, `gzip` and `gzip_static`, `autoindex`,
`rewrite` and regular expressions (PCRE2), `fastcgi`, `proxy`,
`stub_status`, `realip`, `sub`, `auth_basic`, `limit_req`, `map`, `geo`,
`split_clients`, `ssi`, `userid`. Not yet: HTTPS (nginx needs OpenSSL;
Rustux has mbedTLS), HTTP/2, `uwsgi`, `scgi`, `grpc`, `memcached`, mail
and stream.

The master runs as root (it listens on port 80); the workers, which read
the requests and the site's files, run as `www-data`, as does PHP.

## PHP

`php` is the command line (`php -r 'echo PHP_VERSION;'`, `php script.php`);
`php-cgi -b 127.0.0.1:9000` is the FastCGI server nginx talks to,
the `php-cgi` service, as `www-data`: a parent process keeps four children
answering requests at once (`PHP_FCGI_CHILDREN=4` in
`/etc/svc/php-cgi.svc`; more for a busier site), each ending after 1000
requests (`PHP_FCGI_MAX_REQUESTS`) and replaced by the parent.

`/etc/php/php.ini` is PHP's `php.ini-production` with: sessions in
`/var/lib/php/sessions`, errors to `/var/log/php/error.log`, the time zone
UTC, no OPcache yet (it needs shared memory Rustux does not have), no PCRE
JIT (no executable memory), `cgi.fix_pathinfo = 0`. More settings: a file
in `/etc/php/conf.d/`. `svc restart php-cgi` after a change.

Extensions: the core (standard, date, hash, json, random, reflection,
spl, pcre with PCRE2, uri with lexbor), bcmath, calendar, ctype, curl
(HTTPS through the curl port: mbedTLS and Mozilla's certificates),
filter, iconv, mbstring (without `mb_ereg`), pdo, pdo_sqlite, sqlite3,
session, tokenizer, zlib. Not yet: fileinfo, openssl, dom/xml/simplexml,
intl, gd, sodium, mysqli and pdo_mysql (with MariaDB), opcache.

## SQLite

`sqlite3 FILE` (the shell), and the same library inside PHP (`new
PDO('sqlite:/path/db.sqlite')`, `SQLite3`). JSON, full-text search (FTS5),
R*Tree and the maths functions are built in. Rustux has no POSIX record
locks yet, so SQLite locks a database with a lock folder beside it
(`unix-dotfile`): safe between processes, but one writer or reader at a
time, and no WAL journal.

## MariaDB (SV3, 2026-12-09)

```
sudo rpg install mariadb          # FoxDen > Server > MariaDB does the same
sudo cat /etc/mariadb/root-password
php -r '$p = new PDO("mysql:host=127.0.0.1", "root", "PASSWORD"); ...'
```

The `mariadb` package (12.3.4-1; the client and the socket since -2): `mariadbd` (MariaDB 12.3.4) as the
service `mariadb`, run as the user `mysql` (uid 89), on **127.0.0.1:3306**
only. Installing it makes the data folder `/var/lib/mysql`
(`/opt/bin/mariadb-setup`: the system tables, by `mariadbd --bootstrap`)
with root's password, a random one, in `/etc/mariadb/root-password`
(readable by root only); no anonymous users, no test database. Its
settings are `/etc/mariadb/my.cnf` (and `conf.d/*.cnf`; the folder comes
with the package since 12.3.4-3: without it MariaDB stopped at every start
with "Fatal error in defaults handling", as on the PC): InnoDB's buffer
pool 128 MB (up to 512 MB while running), utf8mb4, the error log
`/var/log/mariadb/error.log`. `svc stop` sends TERM: InnoDB writes its
pages out and stops cleanly (`Shutdown complete`); killed after 60 s, its
redo log brings it back to the last commit.

**12.3.4-5, -6** (2026-12-24, 0.3.0; -6 linked again in the C locale,
as every build is now: `BUILDING.md`): rebuilt from the release's commit, so
its published sources are the ones it was built from (12.3.4-4, never
published, was built on 2026-12-09 with settings its recipe did not
have). The same MariaDB; its TLS key, made at the first start, comes
much sooner (wolfSSL's 64-bit big numbers: minutes in QEMU before). An
installed 12.3.4-3 or -4 is upgraded in place: the data, the users,
root's password and the socket are kept, and the service starts again
with the new `mariadbd` (`run-mariadb-upgrade-test.sh`, `docs/TESTS.md`).

**The socket** (12.3.4-2, UX1): MariaDB also listens on the Unix socket
`/run/mysqld/mysqld.sock` (`/run/mysqld` is made for it at each start:
`runtime_dir=mysqld` in its service file). To MySQL clients `localhost`
means that socket, `127.0.0.1` TCP. PHP's `mysqli` and `pdo_mysql` (the
php package, through mysqlnd, PHP's own client) use it for `localhost`
(`mysqli.default_socket` in `/etc/php/php.ini`): `new mysqli('localhost',
USER, PASSWORD, DB)`, or `mysql:unix_socket=/run/mysqld/mysqld.sock` with
PDO. Over the socket a user is `'app'@'localhost'`; over TCP
`'app'@'127.0.0.1'` (`skip-name-resolve`: users are matched by address).

**The client**: `mariadb` (and `mariadb-dump`) in `/opt/bin`:

```
sudo mariadb -uroot -p"$(sudo cat /etc/mariadb/root-password)"
mariadb -uapp -p shop -e 'SELECT COUNT(*) FROM item'
mariadb-dump -uroot -p shop > shop.sql
```

It connects through the socket (its `[client]` section in `my.cnf`), with
line editing and history (`~/.mysql_history`). Its library has no TLS of
its own: connections are this computer's.

Built in: InnoDB, Aria, MyISAM, archive, blackhole, partitioning,
sequences; TLS by wolfSSL. Not built: RocksDB, ColumnStore, Mroonga,
Spider, CONNECT, DuckDB (what they need is not on Rustux), Galera,
plugins as separate files (no `dlopen`), PAM. **Not yet:** `unix_socket`
authentication (users by their Rustux account), the client's TLS.

What Rustux's C library gained for it (2026-12-09): `freopen`, `pread`
and `pwrite` safe between threads (InnoDB's I/O threads share a
descriptor), reads of a regular file that return all asked for (one
message carries 32 KiB; InnoDB took ten short reads as an error),
`O_DSYNC`/`O_SYNC` (an fsync after each write), writable shared file
mappings (a copy written back by `msync` and `munmap`; MariaDB's
transaction coordinator log), `MAP_SYNC` refused (no persistent memory:
InnoDB writes its redo log with `pwrite`, not through a mapping),
`<net/if.h>`, `<netinet/ip.h>`, `<net/if_arp.h>`, `MADV_DONTDUMP`, the
`_IOW`/`_IOR` macros; `rx-clang` links `-l` libraries from the ports'
sysroot only. The ports gained `termcap` (one entry, xterm's) for the
client to come.

## How they are built

The ports (`userspace/ports/README.md`): `sqlite` (the amalgamation),
`pcre2` (the 8-bit library, no JIT), `nginx` (its sources with the output
of its configure made once for Rustux in `objs/`), `php` (its own
configure and Makefile with `tools/rx-cc`, in a copy of the trimmed
sources). `userspace/ports/build-ports.sh sqlite pcre2 nginx php` builds
them; the programs go to `userspace/server/bin/` and are committed, like
the apps' programs, so publishing needs no build of them.

`scripts/make-server-packages.sh OUTDIR` makes the packages from
`userspace/server/NAME/` (`RPG/control`, the scripts, the files) and
those programs. `scripts/publish-repo.sh` (so `scripts/release.sh`)
publishes them with each system: each keeps its own version (the
program's, then `-N` for ours), so an unchanged package is the same file
and is left as it is, and a changed one must have a new `-N` (publishing a
version twice with other contents is refused). A program rebuilt (a new C
library is enough) is a changed package: raise its `-N` in the same
commit. `release.sh` checks this first, `--dry-run` and `--test` too,
against the published repository, before it builds anything (2026-12-23:
jstest 153.8.0-4, rebuilt for 0.2.62 under its old version, stopped the
real build only at publishing). The system's packages are
pruned to the newest three versions; these are kept.

The C library gained for them: wide characters and multibyte text
(UTF-8), `fnmatch`, `glob` (musl's), the rest of C99's maths (musl's
libm), `<fenv.h>`, `<sys/resource.h>`, `<sys/file.h>` (`flock`), record
lock constants for `fcntl`, `system`, `popen`, temporary files
(`mkstemp`, `mkdtemp`, `tmpfile`...), `random`, `strcoll`, `strchrnul`,
`siginfo_t` and more signal numbers, `setitimer` (working since SV2b),
`<sys/un.h>`, `<sys/sysmacros.h>`, `CMSG_*`, `IN6_IS_ADDR_*`, the DNS
header and `dn_skipname`, the full `struct lconv`, and two fixes: IFUNC
relocations are applied before a program's constructors (PHP chooses its
string functions for the CPU), and a program that replaces `environ`
(nginx) no longer crashes `getenv`.

## Test

`scripts/run-server-test.sh` (`TESTS.md`): the three packages installed
with rpg in QEMU, sqlite3, then the site from the host through the
firewall: pages, types, 404, gzip, a directory listing, a rewrite, PHP
with a query string, a form, PDO and SQLite, JSON and PCRE, the access
log; answers larger than nginx's buffers (a 2.4 MB PHP answer,
`phpinfo()`); then the processes: nginx's master and workers, PHP's parent
and children, a slow PHP request not holding up a quick one, a killed
worker replaced; no alerts in nginx's error log. About 2 minutes.

Fixed 2026-12-04 (found on the PC: PHP pages gave 502 Bad Gateway, plain
pages did not): nginx asks `ioctl(FIONREAD)` of an upstream socket when a
read fills its buffer, and the C library answered it only for terminals,
so every PHP answer over about 4 KB failed. The C library now answers it
for network sockets (from netd's data socket, through the kernel's
`RX_INFO_SOCKET`), pipes, socketpairs and files. Also: `poll` no longer
returns 0 before its time limit when a wake-up finds nothing ready
(nginx's workers share their listening socket: "poll() returned no events
without timeout"), and `send`/`recv`/`sendmsg` work on socketpairs (the
master's channels to its workers: "sendmsg() failed (88: Not a socket)";
descriptors still do not pass). PHP's error log is made by the package
(`/var/log/php/error.log`). Packages nginx 1.30.8-3, php 8.5.13-3 (8.5.13-4 and 1.30.8-4 since SV2b: signals, `svc reload nginx`).

## Not yet

- HTTPS in nginx (an OpenSSL port, or nginx on mbedTLS).
- OPcache (shared memory), the PCRE JIT (executable memory),
  `IPV6_V6ONLY`, POSIX record locks (SQLite's WAL).
