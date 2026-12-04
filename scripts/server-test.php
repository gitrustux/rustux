<?php
// scripts/run-server-test.sh's PHP page: served by nginx through php-cgi
// (FastCGI); a query string, a POSTed form, SQLite through PDO.
header('Content-Type: text/plain; charset=utf-8');
// A slow request (another PHP process answers meanwhile)
if (isset($_GET['sleep'])) {
    sleep((int)$_GET['sleep']);
    echo "slept ", getmypid(), "\n";
    exit;
}
$name = $_GET['name'] ?? 'nobody';
echo 'Hello, ', htmlspecialchars($name), "\n";
echo 'PHP ', PHP_MAJOR_VERSION, '.', PHP_MINOR_VERSION, "\n";

$db = new PDO('sqlite:' . sys_get_temp_dir() . '/notes.sqlite');
$db->setAttribute(PDO::ATTR_ERRMODE, PDO::ERRMODE_EXCEPTION);
$db->exec('create table if not exists notes(id integer primary key, body text)');
if ($_SERVER['REQUEST_METHOD'] === 'POST') {
    $note = $_POST['note'] ?? '';
    $st = $db->prepare('insert into notes(body) values (?)');
    $st->execute([$note]);
    echo 'posted: ', $db->query('select body from notes order by id desc limit 1')->fetchColumn(), "\n";
} else {
    $db->exec('delete from notes');
    $st = $db->prepare('insert into notes(body) values (?)');
    foreach (['one', 'two'] as $b) {
        $st->execute([$b]);
    }
    echo 'pdo: ', $db->query('select count(*) from notes')->fetchColumn(), " notes\n";
}
echo 'json: ', json_encode(['fox' => true, 'n' => [1, 2]]), "\n";
echo 'preg: ', preg_replace('/(\w+) (\w+)/', '$2 $1', 'world hello'), "\n";
