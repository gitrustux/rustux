<?php
// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Deleting a report sent from Rustica: the link FoxLabs and diagreport
// gave when it was sent. GET shows a page with a button (so a link
// previewed by a chat program deletes nothing); POST deletes.

require __DIR__ . '/lib.php';

$id = (string)($_REQUEST['id'] ?? '');
$token = (string)($_REQUEST['token'] ?? '');
$json = str_contains($_SERVER['HTTP_ACCEPT'] ?? '', 'application/json');
$dir = inbox();

function page(string $title, string $text, string $form = ''): void {
    header('Content-Type: text/html; charset=utf-8');
    header('Cache-Control: no-store');
    echo '<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width">',
        '<title>', htmlspecialchars($title), '</title><style>body{font:16px/1.5 sans-serif;max-width:40em;margin:3em auto;padding:0 1em;background:#0b0a10;color:#e8e6f0}',
        'button{font:inherit;padding:.4em 1.2em;background:#bd93f9;border:0;border-radius:6px;color:#0b0a10;cursor:pointer}</style></head><body>',
        '<h1>', htmlspecialchars($title), '</h1><p>', htmlspecialchars($text), '</p>', $form, '</body></html>';
    exit;
}

$meta = valid_id($id) && preg_match('/^[0-9a-f]{32}$/', $token) ? json_decode((string)@file_get_contents("$dir/$id.json"), true) : null;
$ok = is_array($meta) && hash_equals($meta['token_sha256'] ?? '', hash('sha256', $token));
if (!$ok) {
    if ($json) {
        reply(404, ['error' => 'no such report (already deleted, or the link is not complete)']);
    }
    http_response_code(404);
    page('Report not found', 'There is no report for this link: it was deleted already, or the link is not complete.');
}
if (($_SERVER['REQUEST_METHOD'] ?? '') === 'POST') {
    @unlink("$dir/$id.tar.gz");
    @unlink("$dir/$id.json");
    if ($json) {
        reply(200, ['deleted' => $id]);
    }
    page('Report deleted', "The report $id is gone from rustux.com.");
}
page(
    'Delete this report?',
    "Report $id, sent " . ($meta['received'] ?? '') . ' (' . round(($meta['bytes'] ?? 0) / 1024) . ' KB). Deleting it cannot be undone.',
    '<form method="post"><input type="hidden" name="id" value="' . htmlspecialchars($id) . '"><input type="hidden" name="token" value="' . htmlspecialchars($token) . '"><button>Delete it</button></form>'
);
