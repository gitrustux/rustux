<?php
// The MariaDB part of the server test (scripts/run-server-test.sh, SV3):
// php server-test-db.php ROOT-PASSWORD [again]
$pw = $argv[1] ?? '';
$again = ($argv[2] ?? '') === 'again';
mysqli_report(MYSQLI_REPORT_OFF);
// A wrong password is refused
$bad = @new mysqli('127.0.0.1', 'root', 'not-' . $pw);
echo 'wrong password: ', $bad->connect_errno ? 'refused ' . $bad->connect_errno : 'ACCEPTED', "\n";
$pdo = new PDO('mysql:host=127.0.0.1;port=3306;charset=utf8mb4', 'root', $pw, [PDO::ATTR_ERRMODE => PDO::ERRMODE_EXCEPTION]);
echo 'version: ', $pdo->query('SELECT VERSION()')->fetchColumn(), "\n";
if (!$again) {
    $pdo->exec('CREATE DATABASE shop');
    $pdo->exec('CREATE TABLE shop.item (id INT AUTO_INCREMENT PRIMARY KEY, name VARCHAR(40) NOT NULL, price DECIMAL(8,2), tags JSON) ENGINE=InnoDB');
    $st = $pdo->prepare('INSERT INTO shop.item (name, price, tags) VALUES (?, ?, ?)');
    foreach ([['fox', 3.50, '["red"]'], ['owl', 2.25, '["brown","night"]'], ['ëlan', 9.00, '[]']] as $r) $st->execute($r);
    // A transaction rolled back leaves nothing
    $pdo->beginTransaction();
    $pdo->exec("INSERT INTO shop.item (name) VALUES ('ghost')");
    $pdo->rollBack();
    $pdo->exec("CREATE USER 'web'@'127.0.0.1' IDENTIFIED BY 'webpw'");
    $pdo->exec("GRANT SELECT ON shop.* TO 'web'@'127.0.0.1'");
}
$m = new mysqli('127.0.0.1', 'root', $pw, 'shop');
$m->set_charset('utf8mb4');
$r = $m->query("SELECT COUNT(*), SUM(price), GROUP_CONCAT(name ORDER BY id), SUM(JSON_LENGTH(tags)) FROM item");
echo ($again ? 'after restart: ' : 'mysqli: '), implode(' ', $r->fetch_row()), "\n";
$r = $m->query("SELECT ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA='shop' AND TABLE_NAME='item'");
echo 'engine: ', $r->fetch_row()[0], "\n";
// "localhost": the Unix socket (/run/mysqld/mysqld.sock, UX1)
$l = new mysqli('localhost', 'root', $pw, 'shop');
if ($l->connect_errno) echo 'localhost: ', $l->connect_error, "\n";
else echo 'localhost: ', $l->host_info, ' ', $l->query('SELECT COUNT(*) FROM item')->fetch_row()[0], "\n";
$u = new PDO('mysql:unix_socket=/run/mysqld/mysqld.sock;dbname=shop', 'root', $pw);
echo 'pdo socket: ', $u->query('SELECT COUNT(*) FROM item')->fetchColumn(), "\n";
