<?php
// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// POST a reviewed report (rustica-diag-DATE-N.tar.gz, Content-Type
// application/gzip, the archive as the body). Answers JSON:
//   201 {"id": "...", "delete": "https://.../delete.php?id=...&token=...",
//        "kept_days": 180}
//   4xx/5xx {"error": "..."}
// Only Rustica's diagnostic reports are taken: a gzip'd tar whose files
// are all under one rustica-diag-* folder, with its manifest.json of
// format 1 (so the inbox cannot be used to keep other files).

require __DIR__ . '/lib.php';

if (($_SERVER['REQUEST_METHOD'] ?? '') !== 'POST') {
    header('Allow: POST');
    reply(405, ['error' => 'POST a report here (see https://rustux.com/rustica/diag/)']);
}
$len = (int)($_SERVER['CONTENT_LENGTH'] ?? 0);
if ($len <= 0) {
    reply(411, ['error' => 'no report in the request']);
}
if ($len > MAX_BYTES) {
    reply(413, ['error' => 'the report is larger than ' . (MAX_BYTES >> 20) . ' MB']);
}
$dir = inbox();
if (!is_dir($dir) || !is_writable($dir)) {
    reply(503, ['error' => 'reports cannot be received right now']);
}
tidy($dir);

// a salted hash of the address, the salt new each day
@mkdir("$dir/.rate", 0700);
$today = gmdate('Ymd');
$saltf = "$dir/.rate/salt-$today";
if (!is_file($saltf)) {
    @file_put_contents($saltf, bin2hex(random_bytes(16)), LOCK_EX);
}
$who = hash('sha256', (string)@file_get_contents($saltf) . ($_SERVER['REMOTE_ADDR'] ?? ''));
$ratef = "$dir/.rate/" . substr($who, 0, 32) . "-$today";
$count = (int)@file_get_contents($ratef);
if ($count >= PER_DAY) {
    reply(429, ['error' => 'too many reports from here today; try again tomorrow']);
}
if (inbox_bytes($dir) + $len > MAX_INBOX) {
    reply(507, ['error' => 'the inbox is full; try again later']);
}

$body = file_get_contents('php://input', false, null, 0, MAX_BYTES + 1);
if ($body === false || strlen($body) === 0 || strlen($body) > MAX_BYTES) {
    reply(400, ['error' => 'the report could not be read']);
}
if (substr($body, 0, 2) !== "\x1f\x8b") {
    reply(415, ['error' => 'not a .tar.gz']);
}
$tar = @gzdecode($body, MAX_UNPACKED);
if ($tar === false) {
    reply(415, ['error' => 'not a .tar.gz (or it unpacks to more than ' . (MAX_UNPACKED >> 20) . ' MB)']);
}
$names = tar_names($tar);
if (!$names) {
    reply(415, ['error' => 'not a tar archive']);
}
$top = null;
$manifest = null;
foreach ($names as $e) {
    $n = ltrim($e['name'], './');
    $first = explode('/', $n)[0];
    if (!preg_match('/^rustica-diag-[0-9A-Za-z-]+$/', $first) || ($top !== null && $first !== $top) || str_contains($n, '..')) {
        reply(422, ['error' => 'not a Rustica diagnostic report (every file in one rustica-diag-* folder)']);
    }
    $top = $first;
    if (!in_array($e['type'], ['0', "\0", '5'], true)) {
        reply(422, ['error' => 'links and special files are not taken']);
    }
    if ($n === "$top/manifest.json") {
        $manifest = json_decode(substr($tar, $e['at'], $e['size']), true);
    }
}
if (!is_array($manifest) || ($manifest['format'] ?? null) !== 1) {
    reply(422, ['error' => 'not a Rustica diagnostic report (no manifest.json of format 1)']);
}

$id = $today . '-' . bin2hex(random_bytes(8));
$token = bin2hex(random_bytes(16));
if (file_put_contents("$dir/$id.tar.gz", $body, LOCK_EX) !== strlen($body)) {
    @unlink("$dir/$id.tar.gz");
    reply(503, ['error' => 'the report could not be kept']);
}
$meta = [
    'id' => $id,
    'received' => gmdate('c'),
    'bytes' => strlen($body),
    'sha256' => hash('sha256', $body),
    'folder' => $top,
    'topic' => is_string($manifest['topic'] ?? null) ? substr($manifest['topic'], 0, 20) : '',
    'device' => is_string($manifest['device'] ?? null) ? substr($manifest['device'], 0, 40) : '',
    'version' => substr((string)($_SERVER['HTTP_X_RUSTICA_VERSION'] ?? ($manifest['version'] ?? '')), 0, 40),
    'files' => count($names),
    // a crash report's crash (LB7): grouped by its signature on the server
    'crash' => is_array($manifest['crash'] ?? null) ? [
        'program' => substr((string)($manifest['crash']['program'] ?? ''), 0, 60),
        'kind' => substr((string)($manifest['crash']['kind'] ?? ''), 0, 80),
        'signature' => substr((string)($manifest['crash']['signature'] ?? ''), 0, 200),
        'count' => (int)($manifest['crash']['count'] ?? 1),
    ] : null,
    'token_sha256' => hash('sha256', $token),
];
file_put_contents("$dir/$id.json", json_encode($meta, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES) . "\n", LOCK_EX);
@chmod("$dir/$id.tar.gz", 0600);
@chmod("$dir/$id.json", 0600);
file_put_contents($ratef, (string)($count + 1), LOCK_EX);

$scheme = (!empty($_SERVER['HTTPS']) && $_SERVER['HTTPS'] !== 'off') || ($_SERVER['HTTP_X_FORWARDED_PROTO'] ?? '') === 'https' ? 'https' : 'http';
$base = $scheme . '://' . ($_SERVER['HTTP_HOST'] ?? 'rustux.com') . rtrim(dirname($_SERVER['SCRIPT_NAME'] ?? '/rustica/diag/upload.php'), '/');
reply(201, ['id' => $id, 'delete' => "$base/delete.php?id=$id&token=$token", 'kept_days' => RETAIN_DAYS]);
