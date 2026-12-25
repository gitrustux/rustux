#!/bin/sh
# In the guest (scripts/run-mariadb-upgrade-test.sh): an older mariadb
# package installed, databases made in it, then the new package installed
# over it. Its lines say how it went.
ready() {   # COUNT: wait until the error log has said it COUNT times
    for i in $(seq 240); do
        [ "$(grep -c 'ready for connections' /var/log/mariadb/error.log 2>/dev/null)" -ge "$1" ] && return 0
        sleep 1
    done
    return 1
}
q() { mariadb -uroot -p"$PW" -N -e "$1"; }
rpg install -y /mnt/old.rpg
echo "OLDPKG status=$?"
rpg list --installed | grep '^mariadb'
ready 1; echo "OLDREADY $?"
PW=$(cat /etc/mariadb/root-password)
q "CREATE DATABASE keep; CREATE TABLE keep.t (id INT PRIMARY KEY, name VARCHAR(20)) ENGINE=InnoDB; INSERT INTO keep.t VALUES (1,'fox'),(2,'owl'),(3,'lynx'); CREATE TABLE keep.a (n INT) ENGINE=Aria; INSERT INTO keep.a VALUES (7); CREATE TABLE keep.m (n INT) ENGINE=MyISAM; INSERT INTO keep.m VALUES (9); CREATE USER 'app'@'localhost' IDENTIFIED BY 'pw1'; GRANT SELECT ON keep.* TO 'app'@'localhost'"
echo "BEFORE: $(q "SELECT COUNT(*), GROUP_CONCAT(name ORDER BY id), @@socket FROM keep.t")"
sha256sum /opt/bin/mariadbd /etc/mariadb/root-password > /tmp/before.sum
rpg install -y /mnt/new.rpg
echo "NEWPKG status=$?"
rpg list --installed | grep '^mariadb'
ready 2; echo "NEWREADY $?"
svc status mariadb | head -2
ls -l /run/mysqld
echo "AFTER: $(q "SELECT COUNT(*), GROUP_CONCAT(name ORDER BY id), @@socket FROM keep.t")"
echo "ENGINES: $(q "SELECT CONCAT((SELECT n FROM keep.a), ',', (SELECT n FROM keep.m), ',', (SELECT ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA='keep' AND TABLE_NAME='t'))")"
echo "APPUSER: $(mariadb -uapp -ppw1 -N -e "SELECT COUNT(*) FROM keep.t")"
sha256sum /opt/bin/mariadbd /etc/mariadb/root-password > /tmp/after.sum
grep -q "$(grep root-password /tmp/before.sum | cut -d' ' -f1)" /tmp/after.sum && echo "PW-KEPT"
grep -q "$(grep mariadbd /tmp/before.sum | cut -d' ' -f1)" /tmp/after.sum || echo "BINARY-NEW"
q "INSERT INTO keep.t VALUES (4,'hare')"
svc restart mariadb
ready 3; echo "RESTARTREADY $?"
echo "RESTARTED: $(q "SELECT COUNT(*) FROM keep.t")"
echo "LOG-ERRORS $(grep -c '\[ERROR\]' /var/log/mariadb/error.log)"
grep '\[ERROR\]' /var/log/mariadb/error.log | head -5
echo UPG-END
