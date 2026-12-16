<?php
// FoxLabs' builder, reached over HTTPS (AI6, LB11 2026-12-16; docs/LAB.md
// "AI6"): passes a few requests to labbuildd on 127.0.0.1:8740, which runs
// each build in a throwaway container. The web server's user cannot start
// containers; this page only forwards. https://rustux.com/rustica/lab-builder/api.php?p=/v1/...
// Headers passed: X-Lab-Token (labbuildd checks it), X-Lab-Target.
header('Cache-Control: no-store');
function fail($code, $msg) {
    http_response_code($code);
    header('Content-Type: application/json');
    echo json_encode(['error' => $msg]);
    exit;
}
$p = $_GET['p'] ?? '';
if (!preg_match('#^/v1/(sdk|builds|builds/[a-f0-9]{16}(/candidate)?)$#', $p)) fail(404, 'no such path');
$m = $_SERVER['REQUEST_METHOD'];
if ($m !== 'GET' && $m !== 'POST') fail(405, 'GET or POST');
$body = '';
if ($m === 'POST') {
    $n = (int)($_SERVER['CONTENT_LENGTH'] ?? 0);
    if ($n <= 0 || $n > (8 << 20)) fail(413, 'a project is at most 8 MB');
    $body = file_get_contents('php://input');
}
$h = ["$m $p HTTP/1.0", 'Host: 127.0.0.1', 'Content-Length: ' . strlen($body), 'Connection: close'];
foreach (['HTTP_X_LAB_TOKEN' => 'X-Lab-Token', 'HTTP_X_LAB_TARGET' => 'X-Lab-Target'] as $k => $name) {
    if (isset($_SERVER[$k]) && preg_match('#^[A-Za-z0-9._+-]{1,200}$#', $_SERVER[$k])) $h[] = "$name: " . $_SERVER[$k];
}
$s = @fsockopen('127.0.0.1', 8740, $errno, $errstr, 5);
if (!$s) fail(503, 'the builder is not running on this server');
stream_set_timeout($s, 60);
fwrite($s, implode("\r\n", $h) . "\r\n\r\n" . $body);
$resp = stream_get_contents($s);
fclose($s);
$i = strpos($resp, "\r\n\r\n");
if ($i === false) fail(502, 'the builder did not answer');
$head = explode("\r\n", substr($resp, 0, $i));
if (!preg_match('#^HTTP/\d\.\d (\d{3})#', $head[0], $mm)) fail(502, 'the builder answered strangely');
http_response_code((int)$mm[1]);
foreach ($head as $l) {
    if (stripos($l, 'Content-Type:') === 0) header($l);
}
echo substr($resp, $i + 4);
