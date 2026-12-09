<?php
// A page reading MariaDB through nginx and php-cgi (server-test-db.php
// made the user and the table)
$m = new mysqli('127.0.0.1', 'web', 'webpw', 'shop');
$m->set_charset('utf8mb4');
$r = $m->query('SELECT name FROM item ORDER BY price DESC LIMIT 1');
header('Content-Type: text/plain');
echo 'dearest: ', $r->fetch_row()[0], "\n";
