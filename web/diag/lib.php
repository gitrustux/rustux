<?php
// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// Diagnostic reports sent from Rustica (FoxLabs AI8-lite, 2026-12-10;
// docs/LAB.md "Sending a report"). Installed at rustux.com/rustica/diag/
// by the handoff; the reports are kept outside the web root, in
// /var/www/rustux.com/diag-inbox (RX_DIAG_INBOX overrides, for the tests).
//
// What is kept: the report as sent (already reviewed and redacted on the
// computer), when it came, its size and SHA-256, the version and topic it
// says, and the SHA-256 of its delete token. Not the sender's address:
// the rate limit counts a salted hash of it that changes every day and is
// thrown away with the day. Reports are removed after RETAIN_DAYS.

const MAX_BYTES = 8 * 1024 * 1024;         // one report (PHP's default post_max_size)
const MAX_UNPACKED = 200 * 1024 * 1024;    // what it may unpack to
const MAX_INBOX = 2 * 1024 * 1024 * 1024;  // all of them
const PER_DAY = 10;                         // reports a day from one address
const RETAIN_DAYS = 180;

function inbox(): string {
    $d = getenv('RX_DIAG_INBOX') ?: dirname(__DIR__, 3) . '/diag-inbox';
    if (!is_dir($d)) {
        @mkdir($d, 0700, true);
    }
    return $d;
}

function reply(int $code, array $body): void {
    http_response_code($code);
    header('Content-Type: application/json');
    header('Cache-Control: no-store');
    echo json_encode($body, JSON_UNESCAPED_SLASHES), "\n";
    exit;
}

function valid_id(string $id): bool {
    return (bool)preg_match('/^\d{8}-[0-9a-f]{16}$/', $id);
}

/** The names in a tar archive (ustar), or null if it is not one */
function tar_names(string $tar): ?array {
    $names = [];
    $n = strlen($tar);
    $off = 0;
    while ($off + 512 <= $n) {
        $h = substr($tar, $off, 512);
        if (trim($h, "\0") === '') {
            return $names; // the end blocks
        }
        // the header's checksum (the field itself counted as spaces)
        $sum = 0;
        for ($i = 0; $i < 512; $i++) {
            $sum += ($i >= 148 && $i < 156) ? 32 : ord($h[$i]);
        }
        $want = octdec(trim(substr($h, 148, 8), " \0"));
        if ($sum !== $want) {
            return null;
        }
        $name = rtrim(substr($h, 0, 100), "\0");
        $prefix = rtrim(substr($h, 345, 155), "\0");
        if (substr($h, 257, 5) === 'ustar' && $prefix !== '') {
            $name = $prefix . '/' . $name;
        }
        $size = octdec(trim(substr($h, 124, 12), " \0"));
        $names[] = ['name' => $name, 'type' => $h[156], 'size' => $size, 'at' => $off + 512];
        $off += 512 + intdiv($size + 511, 512) * 512;
        if (count($names) > 5000) {
            return null;
        }
    }
    return $names;
}

/** Old reports and yesterday's rate counters removed (now and then) */
function tidy(string $dir): void {
    if (mt_rand(0, 19) !== 0) {
        return;
    }
    $cut = time() - RETAIN_DAYS * 86400;
    foreach (glob("$dir/*.json") ?: [] as $m) {
        if (filemtime($m) < $cut) {
            @unlink(substr($m, 0, -5) . '.tar.gz');
            @unlink($m);
        }
    }
    $today = gmdate('Ymd');
    foreach (glob("$dir/.rate/*") ?: [] as $r) {
        if (!str_ends_with($r, "-$today")) {
            @unlink($r);
        }
    }
}

function inbox_bytes(string $dir): int {
    $t = 0;
    foreach (glob("$dir/*.tar.gz") ?: [] as $f) {
        $t += filesize($f);
    }
    return $t;
}
