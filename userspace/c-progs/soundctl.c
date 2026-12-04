// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// soundctl: sound from the console (phase S, docs/SOUND.md).
//
//   soundctl [status]              the volume, muting, the devices and their outputs
//   soundctl volume [N|+N|-N]      set (0-100) or change it
//   soundctl mute|unmute|toggle
//   soundctl test                  a short tone, left then right then both
//   soundctl tone HZ SECONDS [RATE [CHANNELS]]   a sine tone (RATE in Hz, 1 or 2 channels)
//   soundctl play FILE             a WAV file (16-bit PCM, 1 or 2 channels,
//                                  any rate) or an MP3 file (2026-12-03)
//   soundctl event NAME            the system sound for NAME (startup,
//                                  login, logout, shutdown, notification,
//                                  volume): docs/SOUND.md "System sounds"
//   soundctl event --file NAME     only print which file it would play
//   soundctl set-startup FILE|none|default   the startup sound, for
//                                  everyone (root: a copy kept in
//                                  /etc/rustica/sounds, the setting in
//                                  /etc/rustica/sounds.conf)
//
// It talks to soundd (/svc/sound); `play` is also linked as `play`.
//
// System sounds (2026-12-03): a sound theme is a folder of files named by
// the event, /usr/share/sounds/THEME/NAME.wav or .mp3 (a user's own in
// ~/.local/share/sounds/THEME: a mod's slot). Which theme, and each
// event's file or none, come from ~/.config/rustica/sounds.conf, then
// /etc/rustica/sounds.conf (the system's; the only one for startup, which
// plays before anyone logs in):
//   enabled=yes|no     every system sound on or off
//   theme=NAME         the folder (rustica)
//   NAME=/path/file    this event's own file (WAV or MP3), or none

#include <errno.h>
#include <math.h>
#include <strings.h>
#include <sys/stat.h>
#include <unistd.h>
#define MINIMP3_IMPLEMENTATION
#define MINIMP3_NO_SIMD
#include "minimp3.h"
#include <rustux/sound.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int usage(void) {
    fprintf(stderr, "usage: soundctl [status] | volume [N|+N|-N] | mute | unmute | toggle | test\n"
                    "       soundctl tone HZ SECONDS [RATE [CHANNELS]] | play FILE | event [--file] NAME\n");
    return 2;
}

static int control(const char *req) {
    char out[4096];
    if (rx_sound_control(req, out, sizeof out) < 0) {
        fprintf(stderr, "soundctl: the sound service is not running (svc status sound)\n");
        return 1;
    }
    if (!strncmp(out, "error: ", 7)) {
        fprintf(stderr, "soundctl: %s", out + 7);
        return 1;
    }
    // Everything but the final "ok"
    char *end = strstr(out, "ok\n");
    if (end && (end == out || end[-1] == '\n')) *end = 0;
    fputs(out, stdout);
    return 0;
}

// `seconds` of a sine at `hz` (amplitude 0.5), on channel `which` (0
// left, 1 right, 2 both) of a stream at rate and channels
static int tone(rx_sound_t *s, double hz, double seconds, int which) {
    enum { CHUNK = 1024 };
    int16_t buf[CHUNK * 2];
    size_t total = (size_t)(seconds * s->rate);
    double ph = 0, step = 2 * M_PI * hz / s->rate;
    for (size_t done = 0; done < total;) {
        size_t n = total - done < CHUNK ? total - done : CHUNK;
        for (size_t i = 0; i < n; i++) {
            int16_t v = (int16_t)(sin(ph) * 16383);
            ph += step;
            if (ph > 2 * M_PI) ph -= 2 * M_PI;
            if (s->channels == 1) buf[i] = v;
            else {
                buf[2 * i] = which == 1 ? 0 : v;
                buf[2 * i + 1] = which == 0 ? 0 : v;
            }
        }
        ssize_t w = rx_sound_write(s, buf, n);
        if (w < 0) return (int)w;
        done += n;
    }
    return 0;
}

static int open_stream(rx_sound_t *s, uint32_t rate, uint32_t ch) {
    int r = rx_sound_open(s, rate, ch);
    // The sound service starting as the desktop does (the startup sound):
    // a few seconds for it to appear (2026-12-04)
    for (int i = 0; r == -ENOENT && i < 50; i++) {
        usleep(100000);
        r = rx_sound_open(s, rate, ch);
    }
    if (r < 0) fprintf(stderr, "soundctl: cannot play: %s\n", r == -ENOENT ? "the sound service is not running" : strerror(-r));
    return r;
}

static uint32_t le32(const uint8_t *p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24; }
static uint16_t le16(const uint8_t *p) { return (uint16_t)(p[0] | p[1] << 8); }

// An MP3 file, decoded a frame at a time (minimp3)
static int play_mp3(FILE *f, const char *path) {
    static uint8_t in[16384];
    static mp3dec_t dec;
    static mp3d_sample_t pcm[MINIMP3_MAX_SAMPLES_PER_FRAME];
    mp3dec_init(&dec);
    rx_sound_t s;
    int open = 0, frames = 0;
    uint32_t rate = 0, chans = 0;
    size_t have = 0;
    int eof = 0;
    for (;;) {
        if (!eof && have < sizeof in) {
            size_t got = fread(in + have, 1, sizeof in - have, f);
            if (!got) eof = 1;
            have += got;
        }
        if (!have) break;
        mp3dec_frame_info_t info;
        int n = mp3dec_decode_frame(&dec, in, (int)have, pcm, &info);
        if (info.frame_bytes == 0) {
            if (eof) break;
            if (have == sizeof in) have = 0; // nothing in a full buffer: skip it
            continue;
        }
        memmove(in, in + info.frame_bytes, have - (size_t)info.frame_bytes);
        have -= (size_t)info.frame_bytes;
        if (n <= 0) continue;
        if (!open || (uint32_t)info.hz != rate || (uint32_t)info.channels != chans) {
            if (open) {
                rx_sound_drain(&s);
                rx_sound_close(&s);
            }
            rate = (uint32_t)info.hz;
            chans = (uint32_t)info.channels;
            if (chans < 1 || chans > 2 || open_stream(&s, rate, chans) < 0) return 1;
            open = 1;
        }
        if (rx_sound_write(&s, pcm, (uint32_t)n) < 0) break;
        frames++;
    }
    if (open) {
        rx_sound_drain(&s);
        rx_sound_close(&s);
    }
    if (!frames) {
        fprintf(stderr, "soundctl: %s: no MP3 sound in it\n", path);
        return 1;
    }
    return 0;
}

static int play(const char *path) {
    FILE *f = fopen(path, "rb");
    if (!f) {
        fprintf(stderr, "soundctl: %s: %s\n", path, strerror(errno));
        return 1;
    }
    uint8_t h[12];
    size_t hn = fread(h, 1, 12, f);
    // MP3: an ID3 tag or a frame's sync bits first
    if (hn >= 3 && (!memcmp(h, "ID3", 3) || (h[0] == 0xFF && (h[1] & 0xE0) == 0xE0))) {
        rewind(f);
        int r = play_mp3(f, path);
        fclose(f);
        return r;
    }
    if (hn != 12 || memcmp(h, "RIFF", 4) || memcmp(h + 8, "WAVE", 4)) {
        fprintf(stderr, "soundctl: %s: not a WAV or MP3 file\n", path);
        fclose(f);
        return 1;
    }
    uint32_t rate = 0, chans = 0, bits = 0, fmt = 0;
    for (;;) {
        uint8_t c[8];
        if (fread(c, 1, 8, f) != 8) {
            fprintf(stderr, "soundctl: %s: no sound in it\n", path);
            fclose(f);
            return 1;
        }
        uint32_t len = le32(c + 4);
        if (!memcmp(c, "fmt ", 4)) {
            uint8_t b[40];
            size_t k = len < sizeof b ? len : sizeof b;
            if (fread(b, 1, k, f) != k) break;
            fmt = le16(b);
            chans = le16(b + 2);
            rate = le32(b + 4);
            bits = le16(b + 14);
            if (fmt == 0xFFFE && k >= 26) fmt = le16(b + 24); // WAVE_FORMAT_EXTENSIBLE: its subformat
            fseek(f, (long)(len - k + (len & 1)), SEEK_CUR);
        } else if (!memcmp(c, "data", 4)) {
            if (fmt != 1 || bits != 16 || chans < 1 || chans > 2 || rate < 8000 || rate > 192000) {
                fprintf(stderr, "soundctl: %s: only 16-bit PCM in 1 or 2 channels (this is format %u, %u bits, %u channels, %u Hz)\n", path, fmt,
                        bits, chans, rate);
                fclose(f);
                return 1;
            }
            rx_sound_t s;
            if (open_stream(&s, rate, chans) < 0) {
                fclose(f);
                return 1;
            }
            static int16_t buf[8192];
            uint32_t left = len;
            while (left) {
                size_t want = left < sizeof buf ? left : sizeof buf;
                size_t got = fread(buf, 1, want, f);
                if (!got) break;
                got -= got % (2 * chans);
                if (rx_sound_write(&s, buf, got / (2 * chans)) < 0) break;
                left -= (uint32_t)got;
            }
            rx_sound_drain(&s);
            rx_sound_close(&s);
            fclose(f);
            return 0;
        } else {
            fseek(f, (long)(len + (len & 1)), SEEK_CUR);
        }
    }
    fclose(f);
    return 1;
}

// ---- system sounds (2026-12-03) ----

static const char *EVENTS[] = { "startup", "login", "logout", "shutdown", "notification", "volume", 0 };

// KEY's value in a sounds.conf (KEY=VALUE lines, # comments) into v
static int conf_value(const char *path, const char *key, char *v, size_t cap) {
    FILE *f = fopen(path, "r");
    if (!f) return 0;
    char line[600];
    size_t kl = strlen(key);
    int found = 0;
    while (fgets(line, sizeof line, f)) {
        if (line[0] == '#') continue;
        line[strcspn(line, "\r\n")] = 0;
        if (!strncmp(line, key, kl) && line[kl] == '=') {
            snprintf(v, cap, "%s", line + kl + 1);
            found = 1;
        }
    }
    fclose(f);
    return found;
}

// The user's file first (not for startup: it plays before anyone logs in),
// then the system's
static int setting(const char *event, const char *key, char *v, size_t cap) {
    const char *home = getenv("HOME");
    if (home && *home && strcmp(event, "startup")) {
        char p[512];
        snprintf(p, sizeof p, "%s/.config/rustica/sounds.conf", home);
        if (conf_value(p, key, v, cap)) return 1;
    }
    return conf_value("/etc/rustica/sounds.conf", key, v, cap);
}

static int readable(const char *p) { return access(p, R_OK) == 0; }

// The file for an event, or 0 (off, none, or no such sound)
static int event_file(const char *event, char *out, size_t cap) {
    char v[512] = "";
    if (setting(event, "enabled", v, sizeof v) && (!strcmp(v, "no") || !strcmp(v, "off"))) return 0;
    if (setting(event, event, v, sizeof v) && v[0]) {
        if (!strcmp(v, "none")) return 0;
        if (v[0] == '/' && readable(v)) {
            snprintf(out, cap, "%s", v);
            return 1;
        }
    }
    char theme[64] = "rustica";
    if (setting(event, "theme", v, sizeof v) && v[0] && !strchr(v, '/') && strcmp(v, "..")) snprintf(theme, sizeof theme, "%s", v);
    const char *home = getenv("HOME");
    const char *exts[] = { "wav", "mp3" };
    for (int pass = 0; pass < 2; pass++) {
        const char *t = pass ? "rustica" : theme;
        for (int e = 0; e < 2; e++) {
            if (home && *home && strcmp(event, "startup")) {
                snprintf(out, cap, "%s/.local/share/sounds/%s/%s.%s", home, t, event, exts[e]);
                if (readable(out)) return 1;
            }
            snprintf(out, cap, "/usr/share/sounds/%s/%s.%s", t, event, exts[e]);
            if (readable(out)) return 1;
        }
    }
    return 0;
}

static int event(const char *name, int only_file) {
    int known = 0;
    for (int i = 0; EVENTS[i]; i++) known |= !strcmp(EVENTS[i], name);
    if (!known) {
        fprintf(stderr, "soundctl: %s? (startup, login, logout, shutdown, notification, volume)\n", name);
        return 2;
    }
    char path[600];
    if (!event_file(name, path, sizeof path)) {
        if (only_file) printf("none\n");
        return 0;
    }
    if (only_file) {
        printf("%s\n", path);
        return 0;
    }
    // At startup the sound service may not be up yet: wait for it (15 s)
    if (!strcmp(name, "startup")) {
        char out[256];
        for (int i = 0; i < 60 && rx_sound_control("status", out, sizeof out) < 0; i++) usleep(250000);
    }
    return play(path);
}

// KEY=VALUE into /etc/rustica/sounds.conf (the line replaced; an empty
// value takes it away)
static int set_system(const char *key, const char *value) {
    static char text[16384];
    size_t n = 0;
    FILE *f = fopen("/etc/rustica/sounds.conf", "r");
    char line[600];
    size_t kl = strlen(key);
    if (f) {
        while (fgets(line, sizeof line, f)) {
            if (!strncmp(line, key, kl) && line[kl] == '=') continue;
            size_t l = strlen(line);
            if (n + l < sizeof text) {
                memcpy(text + n, line, l);
                n += l;
            }
        }
        fclose(f);
    }
    if (*value) n += (size_t)snprintf(text + n, sizeof text - n, "%s=%s\n", key, value);
    FILE *o = fopen("/etc/rustica/sounds.conf.new", "w");
    if (!o) {
        perror("/etc/rustica/sounds.conf");
        return 1;
    }
    fwrite(text, 1, n, o);
    fclose(o);
    chmod("/etc/rustica/sounds.conf.new", 0644);
    if (rename("/etc/rustica/sounds.conf.new", "/etc/rustica/sounds.conf")) {
        perror("/etc/rustica/sounds.conf");
        return 1;
    }
    return 0;
}

static int set_startup(const char *file) {
    if (geteuid() != 0) {
        fprintf(stderr, "soundctl: the startup sound is the computer's: root (sudo soundctl set-startup ...)\n");
        return 1;
    }
    if (!strcmp(file, "default")) return set_system("startup", "");
    if (!strcmp(file, "none")) return set_system("startup", "none");
    const char *dot = strrchr(file, '.');
    if (!dot || (strcasecmp(dot, ".wav") && strcasecmp(dot, ".mp3"))) {
        fprintf(stderr, "soundctl: %s: a .wav or .mp3 file\n", file);
        return 1;
    }
    FILE *in = fopen(file, "rb");
    if (!in) {
        fprintf(stderr, "soundctl: %s: %s\n", file, strerror(errno));
        return 1;
    }
    mkdir("/etc/rustica/sounds", 0755);
    char dst[64];
    snprintf(dst, sizeof dst, "/etc/rustica/sounds/startup.%s", !strcasecmp(dot, ".mp3") ? "mp3" : "wav");
    FILE *out = fopen(dst, "wb");
    if (!out) {
        fprintf(stderr, "soundctl: %s: %s\n", dst, strerror(errno));
        fclose(in);
        return 1;
    }
    static char buf[65536];
    size_t k;
    while ((k = fread(buf, 1, sizeof buf, in)) > 0) fwrite(buf, 1, k, out);
    fclose(in);
    fclose(out);
    chmod(dst, 0644);
    return set_system("startup", dst);
}

int main(int argc, char **argv) {
    const char *prog = strrchr(argv[0], '/') ? strrchr(argv[0], '/') + 1 : argv[0];
    if (!strcmp(prog, "play")) {
        if (argc != 2) {
            fprintf(stderr, "usage: play FILE (WAV or MP3)\n");
            return 2;
        }
        return play(argv[1]);
    }
    if (argc == 1 || !strcmp(argv[1], "status")) return control("status");
    const char *c = argv[1];
    if (!strcmp(c, "-h") || !strcmp(c, "--help")) {
        usage();
        return 0;
    }
    if (!strcmp(c, "volume")) {
        if (argc == 2) return control("status");
        char req[64];
        snprintf(req, sizeof req, "volume %s", argv[2]);
        return control(req);
    }
    if (!strcmp(c, "mute") || !strcmp(c, "unmute") || !strcmp(c, "toggle")) return control(c);
    if (!strcmp(c, "play") && argc == 3) return play(argv[2]);
    if (!strcmp(c, "event") && argc == 3) return event(argv[2], 0);
    if (!strcmp(c, "set-startup") && argc == 3) return set_startup(argv[2]);
    if (!strcmp(c, "event") && argc == 4 && !strcmp(argv[2], "--file")) return event(argv[3], 1);
    if (!strcmp(c, "test")) {
        rx_sound_t s;
        if (open_stream(&s, RX_SOUND_RATE, 2) < 0) return 1;
        printf("left, right, both\n");
        fflush(stdout);
        int r = tone(&s, 523.25, 0.5, 0);
        if (!r) r = tone(&s, 659.25, 0.5, 1);
        if (!r) r = tone(&s, 783.99, 0.7, 2);
        rx_sound_drain(&s);
        rx_sound_close(&s);
        return r < 0;
    }
    if (!strcmp(c, "tone") && argc >= 4) {
        double hz = atof(argv[2]), secs = atof(argv[3]);
        uint32_t rate = argc > 4 ? (uint32_t)atoi(argv[4]) : RX_SOUND_RATE;
        uint32_t ch = argc > 5 ? (uint32_t)atoi(argv[5]) : 2;
        if (hz <= 0 || secs <= 0 || secs > 600) return usage();
        rx_sound_t s;
        if (open_stream(&s, rate, ch) < 0) return 1;
        int r = tone(&s, hz, secs, 2);
        rx_sound_drain(&s);
        rx_sound_close(&s);
        return r < 0;
    }
    return usage();
}
