# The guest's half of scripts/run-server-test.sh (run there from its disk:
# sh /mnt/t.sh, or sh /mnt/t.sh log for nginx's access log): the server
# packages installed as an administrator would, then used.
if [ "$1" = log ]; then
    cat /var/log/nginx/access.log
    exit 0
fi
# nginx's error log, between markers (the test fails on alerts)
if [ "$1" = errors ]; then
    echo ERRORS-START
    cat /var/log/nginx/error.log
    echo ERRORS-END
    exit 0
fi
# The processes: nginx's master and workers, php-cgi's parent and children
if [ "$1" = ps ]; then
    echo PS-START
    ps | grep -E " (nginx|php-cgi)"
    echo PS-END
    exit 0
fi
# A worker killed: the master starts another (SIGCHLD)
if [ "$1" = killworker ]; then
    set -- $(ps | grep www-data | grep nginx | head -n 1)
    echo "KILLED $1"
    kill $1
    sleep 3
    exit 0
fi

# rpg service (FoxDen step FD8): the bundle's services restarted and
# looked at
if [ "$1" = service ]; then
    rpg service restart web-server
    echo "SVC status=$?"
    sleep 3
    rpg service status nginx | head -n 3
    echo SVC-END
    exit 0
fi

# svc reload nginx (SV2b, 2026-12-08: SIGHUP to its master): a header
# added to the configuration, then the master's pid before and after
if [ "$1" = reload ]; then
    m1=$(cat /run/nginx.pid)
    echo 'add_header X-Reloaded yes always;' > /etc/nginx/default.d/zz-reload.conf
    svc reload nginx
    echo "RELOAD status=$?"
    sleep 4
    echo "MASTER $m1 $(cat /run/nginx.pid)"
    exit 0
fi

# SpiderMonkey's checks (2026-12-07, W4d): the jstest package installed
# and run
if [ "$1" = js ]; then
    rpg install -y /mnt/pkgs/jstest_*.rpg > /dev/null 2>&1
    echo "JSPKG status=$?"
    jstest
    echo "JS-END status=$?"
    exit 0
fi

# MariaDB (SV3, 2026-12-09): the package, PHP's mysqli and PDO, a restart
if [ "$1" = db ]; then
    rpg install -y /mnt/pkgs/mariadb_*.rpg
    echo "DBPKG status=$?"
    # Its settings' folder (G3, 2026-12-22): my.cnf names it with
    # !includedir; without it MariaDB stops ("Fatal error in defaults
    # handling", the PC's)
    test -d /etc/mariadb/conf.d && echo "CONFD there"
    mariadb --print-defaults > /dev/null 2>&1; echo "DEFAULTS status=$?"
    mv /etc/mariadb/conf.d /tmp/confd-away
    mariadb --print-defaults 2>&1 | head -2; echo "NOCONFD status=$?"
    mv /tmp/confd-away /etc/mariadb/conf.d
    for i in $(seq 120); do grep -q "ready for connections" /var/log/mariadb/error.log 2>/dev/null && break; sleep 1; done
    svc status mariadb | head -4
    ls -l /etc/mariadb/root-password
    PW=$(cat /etc/mariadb/root-password)
    php /mnt/db.php "$PW"
    # The mariadb client (UX1): over the socket, as root with its password
    ls -l /run/mysqld
    mariadb -uroot -p"$PW" -N -e "SELECT CONCAT('client: ', COUNT(*), ' ', @@socket) FROM shop.item"
    echo "SELECT name FROM item ORDER BY price DESC LIMIT 1;" | mariadb -uroot -p"$PW" -N shop > /tmp/db-stdin.txt
    echo "client stdin: $(cat /tmp/db-stdin.txt)"
    mariadb-dump -uroot -p"$PW" shop item > /tmp/shop.sql
    echo "dump inserts: $(grep -c 'INSERT INTO' /tmp/shop.sql)"
    cp /mnt/dbweb.php /var/www/html/db.php
    echo DB-WEB-READY
    exit 0
fi
if [ "$1" = dbrestart ]; then
    svc restart mariadb
    for i in $(seq 120); do [ "$(grep -c 'ready for connections' /var/log/mariadb/error.log)" -ge 2 ] && break; sleep 1; done
    php /mnt/db.php "$(cat /etc/mariadb/root-password)" again
    svc stop mariadb
    sleep 3
    echo "SHUTDOWNS $(grep -c 'Shutdown complete' /var/log/mariadb/error.log)"
    grep -E "ERROR" /var/log/mariadb/error.log | head -5
    echo DB-END
    exit 0
fi

# 1. The packages (rpg install: their files, users, services)
rpg install -y /mnt/pkgs/sqlite3_*.rpg /mnt/pkgs/nginx_*.rpg /mnt/pkgs/php_*.rpg
echo "INSTALLED status=$?"
# The bundle (FoxDen step FD8: Kind service; what it depends on is there)
rpg install -y /mnt/pkgs/web-server_*.rpg
echo "BUNDLE status=$?"
rpg list --kind service
echo KINDS-END
rpg list --installed

# 2. SQLite (sqlite3 is found in /opt/bin by PATH)
mkdir -p /tmp/srv
cd /tmp/srv
sqlite3 db.sqlite "create table person(id integer primary key, name text);
create table project(id integer primary key, owner int, title text, stars int);
insert into person(name) values ('Ada'), ('Linus');
insert into project(owner, title, stars) values (1, 'Rustux', 3), (2, 'Other', 2), (1, 'Rustica', 1);"
sqlite3 db.sqlite "select 'join: ' || p.name || '|' || j.title || '|' || j.stars from person p join project j on j.owner = p.id where j.title = 'Rustux';
select 'sum: ' || sum(stars) from project;
select 'avg: ' || printf('%.1f', avg(stars)) from project;
select 'json: ' || json_array(1,2,3) || '|' || json_extract('{\"n\":\"Ada\"}', '\$.n');"
sqlite3 db.sqlite "create virtual table docs using fts5(body);
insert into docs values ('a quick fox document'), ('nothing here');
select 'fts: ' || body from docs where docs match 'fox';"
sqlite3 db.sqlite "select 'again: ' || count(*) || ' rows, integrity ' || (select integrity_check from pragma_integrity_check) from project;"
echo SQLITE-DONE

# 3. The site: the test's files in nginx's default site, a directory
#    listing and a rewrite added through /etc/nginx/default.d
cp -r /mnt/www/* /var/www/html/
echo 'location /files/ { autoindex on; }' > /etc/nginx/default.d/files.conf
echo 'rewrite ^/hello/(\w+)$ /test.php?name=$1 last;' > /etc/nginx/default.d/hello.conf
nginx -t
svc restart nginx
# The firewall lets no new connections in but SSH's: the administrator
# opens the web server's port (FD8: rpg service, as FoxDen > Server does)
rpg service open-ports web-server
sleep 3
svc list
if ss -ltn 2>/dev/null | grep -q ':80 '; then echo NGINX-UP; else echo NGINX-FAILED; logs -t nginx | tail; cat /var/log/nginx/error.log; fi
if ss -ltn 2>/dev/null | grep -q '127.0.0.1:9000 '; then echo PHP-UP; else echo PHP-FAILED; logs -t php-cgi | tail; fi
