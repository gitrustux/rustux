// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

//! A VT100/xterm-style terminal: the grid of cells that the bytes from a
//! pseudo-terminal change. The same sequences as the text console (the
//! kernel's `drivers/display/console.rs`), with true colour kept as is:
//!
//! - UTF-8 text; BS, HT, LF/VT/FF (with CR: newline mode, as the console),
//!   CR, BEL; ESC 7/8, D, M, E, c; OSC 0/2 sets the title; OSC 52 sets
//!   the clipboard (programs may write it, never read it)
//! - CSI A B C D E F G ` H f d e a (cursor), J K X (erase), L M (lines),
//!   @ P (characters), S T (scroll), r (region), s u, m (bold, dim, italic
//!   as normal, underline, reverse, 16, 256 and true colours), ?25 (cursor),
//!   ?7 (wrap), ?1049/?1047/?47 (alternate screen), 20 (newline mode),
//!   n (5: status, 6: cursor position), c (device attributes)
//! - a scrollback of SCROLLBACK lines (not for the alternate screen)
//! - double-width characters (S2, 2026-12-22): a wide character (CJK, most
//!   emoji: `wcwidth` 2, libc's table) takes its cell and the next, which
//!   holds CONT; one that does not fit at the end of a line goes to the
//!   next, the cell left a PAD blank. Writing or erasing either half
//!   clears the other. A combining mark (width 0) is kept with the
//!   character before it (one per cell; more are dropped)

use std::collections::VecDeque;

pub const SCROLLBACK: usize = 5000;
/// The longest OSC sequence kept (OSC 52 carries the clipboard)
const OSC_MAX: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Color {
    Default,
    Index(u8),
    Rgb(u32),
}

pub const BOLD: u8 = 1;
pub const UNDERLINE: u8 = 2;
pub const REVERSE: u8 = 4;
pub const DIM: u8 = 8;
/// A wide character's first cell (the next holds CONT)
pub const WIDE: u8 = 0x10;
/// A blank left at the end of a line by a wide character that went on to
/// the next: not part of the text (copy, a rewrap)
pub const PAD: u8 = 0x20;
/// The second cell of a wide character
pub const CONT: char = '\0';
/// On a line's last cell: the line goes on in the next (written past the
/// right margin), so a resize joins them again and wraps anew
pub const WRAPPED: u8 = 0x80;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    pub ch: char,
    /// A combining mark drawn over ch, '\0' if none
    pub mark: char,
    pub fg: Color,
    pub bg: Color,
    pub attr: u8,
}

impl Cell {
    pub const BLANK: Cell = Cell { ch: ' ', mark: '\0', fg: Color::Default, bg: Color::Default, attr: 0 };
}

#[derive(Clone, Copy)]
struct Saved {
    x: usize,
    y: usize,
    fg: Color,
    bg: Color,
    attr: u8,
}

enum State {
    Ground,
    Esc,
    Csi,
    Osc,
    OscEsc,
    Charset,
}

pub struct Term {
    pub cols: usize,
    pub rows: usize,
    pub lines: Vec<Vec<Cell>>,
    pub scrollback: VecDeque<Vec<Cell>>,
    alt_saved: Option<(Vec<Vec<Cell>>, Saved)>,
    pub cx: usize,
    pub cy: usize,
    fg: Color,
    bg: Color,
    attr: u8,
    saved: Saved,
    top: usize,
    bottom: usize,
    wrap_pending: bool,
    autowrap: bool,
    newline_mode: bool,
    pub cursor_visible: bool,
    state: State,
    params: Vec<u32>,
    private: bool,
    osc: Vec<u8>,
    utf8: Vec<u8>,
    /// Set by OSC 0 or 2
    pub title: String,
    /// Text a program put on the clipboard (OSC 52), for the window to take
    pub clipboard: Option<String>,
    /// Answers to the program (cursor position, device attributes)
    pub replies: Vec<u8>,
    /// Lines pushed into the scrollback since this was last cleared
    pub scrolled: usize,
    /// Changed since this was last cleared
    pub dirty: bool,
    pub bell: bool,
}

impl Term {
    pub fn new(cols: usize, rows: usize) -> Term {
        let (cols, rows) = (cols.max(2), rows.max(2));
        let blank = Saved { x: 0, y: 0, fg: Color::Default, bg: Color::Default, attr: 0 };
        Term {
            cols,
            rows,
            lines: vec![vec![Cell::BLANK; cols]; rows],
            scrollback: VecDeque::new(),
            alt_saved: None,
            cx: 0,
            cy: 0,
            fg: Color::Default,
            bg: Color::Default,
            attr: 0,
            saved: blank,
            top: 0,
            bottom: rows - 1,
            wrap_pending: false,
            autowrap: true,
            newline_mode: true,
            cursor_visible: true,
            state: State::Ground,
            params: Vec::new(),
            private: false,
            osc: Vec::new(),
            utf8: Vec::new(),
            title: String::new(),
            clipboard: None,
            replies: Vec::new(),
            scrolled: 0,
            dirty: true,
            bell: false,
        }
    }

    pub fn alternate(&self) -> bool {
        self.alt_saved.is_some()
    }

    fn blank(&self) -> Cell {
        // Erasing uses the current background (xterm's behaviour)
        Cell { ch: ' ', mark: '\0', fg: self.fg, bg: self.bg, attr: 0 }
    }

    /// Cells a..b of line y and their neighbours: half a wide character
    /// left alone (its other half written over or erased) becomes a blank
    /// in its colours
    fn heal(&mut self, y: usize, a: usize, b: usize) {
        let cols = self.cols;
        let line = &mut self.lines[y];
        let (a, b) = (a.saturating_sub(1), (b + 1).min(cols));
        for x in a..b {
            let c = line[x];
            let orphan = if c.ch == CONT {
                x == 0 || line[x - 1].attr & WIDE == 0
            } else if c.attr & WIDE != 0 {
                x + 1 >= cols || line[x + 1].ch != CONT
            } else {
                false
            };
            if orphan {
                line[x] = Cell { ch: ' ', mark: '\0', fg: c.fg, bg: c.bg, attr: c.attr & WRAPPED };
            }
        }
    }

    /// A new size (2026-12-04: text was cut off and lost on a resize). On
    /// the main screen the lines are wrapped anew: lines that went on past
    /// the right margin (WRAPPED) are joined and wrapped at the new width,
    /// the scrollback with them, and the cursor stays on its character;
    /// rows that no longer fit go to the scrollback and come back when the
    /// window grows. The alternate screen (full-screen programs, which draw
    /// again at the new size) is cut or padded.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(2), rows.max(2));
        if cols == self.cols && rows == self.rows {
            return;
        }
        if let Some((main, mut msaved)) = self.alt_saved.take() {
            // the main screen kept underneath (its cursor in msaved):
            // wrapped anew as well
            let alt = std::mem::replace(&mut self.lines, main);
            let (cx, cy) = (self.cx, self.cy);
            self.cx = msaved.x.min(self.cols - 1);
            self.cy = msaved.y.min(self.rows - 1);
            self.rewrap(cols, rows);
            let main = std::mem::replace(&mut self.lines, alt);
            msaved.x = self.cx;
            msaved.y = self.cy;
            self.alt_saved = Some((main, msaved));
            self.cx = cx;
            self.cy = cy;
            for l in self.lines.iter_mut() {
                l.resize(cols, Cell::BLANK);
                if let Some(c) = l.last_mut() {
                    c.attr &= !WRAPPED;
                }
            }
            self.lines.truncate(rows);
            while self.lines.len() < rows {
                self.lines.push(vec![Cell::BLANK; cols]);
            }
        } else {
            self.rewrap(cols, rows);
        }
        self.cols = cols;
        self.rows = rows;
        self.top = 0;
        self.bottom = rows - 1;
        self.cx = self.cx.min(cols - 1);
        self.cy = self.cy.min(rows - 1);
        self.saved.x = self.saved.x.min(cols - 1);
        self.saved.y = self.saved.y.min(rows - 1);
        self.wrap_pending = false;
        self.dirty = true;
    }

    fn is_blank(c: &Cell) -> bool {
        c.ch == ' ' && c.bg == Color::Default && c.attr & !WRAPPED == 0
    }

    /// The scrollback and lines wrapped at cols, rows of them on the screen,
    /// the cursor (cx, cy) moved with its character
    fn rewrap(&mut self, cols: usize, rows: usize) {
        let sb = self.scrollback.len();
        let cur_row = sb + self.cy.min(self.lines.len().saturating_sub(1));
        let mut phys: Vec<Vec<Cell>> = self.scrollback.drain(..).collect();
        phys.append(&mut self.lines);
        // rows below the cursor that are empty are only the screen's: dropped
        let mut keep = cur_row + 1;
        for (i, l) in phys.iter().enumerate().skip(cur_row + 1) {
            if l.iter().any(|c| !Self::is_blank(c)) {
                keep = i + 1;
            }
        }
        phys.truncate(keep.max(cur_row + 1));
        // the logical lines; where the cursor is in them
        let mut logical: Vec<Vec<Cell>> = Vec::new();
        let mut cur = (0usize, 0usize);
        let mut acc: Vec<Cell> = Vec::new();
        for (i, mut l) in phys.into_iter().enumerate() {
            let wrapped = l.last().is_some_and(|c| c.attr & WRAPPED != 0);
            if let Some(c) = l.last_mut() {
                c.attr &= !WRAPPED;
            }
            if i == cur_row {
                cur = (logical.len(), acc.len() + self.cx);
            }
            if !wrapped {
                while l.last().is_some_and(Self::is_blank) {
                    l.pop();
                }
            }
            if l.last().is_some_and(|c| c.attr & PAD != 0) {
                l.pop();
            }
            acc.extend(l);
            if !wrapped {
                logical.push(std::mem::take(&mut acc));
            }
        }
        if !acc.is_empty() {
            logical.push(acc);
        }
        if logical.len() <= cur.0 {
            logical.resize(cur.0 + 1, Vec::new());
        }
        // wrapped at the new width
        let mut out: Vec<Vec<Cell>> = Vec::new();
        let mut cursor = (0usize, 0usize);
        for (li, l) in logical.into_iter().enumerate() {
            let start = out.len();
            let need = if li == cur.0 { l.len().max(cur.1 + 1) } else { l.len() };
            // rows of cols cells; a wide character that would be split goes
            // to the next row, a PAD blank left in its place
            let mut row: Vec<Cell> = Vec::with_capacity(cols);
            let mut at = (start, 0usize);
            for i in 0..need {
                let c = l.get(i).copied().unwrap_or(Cell::BLANK);
                let w = if c.attr & WIDE != 0 && cols >= 2 { 2 } else { 1 };
                if row.len() + w > cols {
                    if row.len() < cols {
                        row.push(Cell { attr: PAD, ..Cell::BLANK });
                    }
                    row[cols - 1].attr |= WRAPPED;
                    out.push(std::mem::replace(&mut row, Vec::with_capacity(cols)));
                }
                if li == cur.0 && i == cur.1 {
                    at = (out.len(), row.len());
                }
                row.push(c);
            }
            if li == cur.0 && cur.1 >= need {
                at = (out.len(), row.len());
            }
            row.resize(cols, Cell::BLANK);
            out.push(row);
            if li == cur.0 {
                cursor = at;
                if cursor.1 >= cols {
                    cursor.1 = cols - 1;
                }
            }
        }
        // the screen: the last rows, with the cursor's row on it
        let total = out.len();
        let top = total.saturating_sub(rows).min(cursor.0);
        let mut screen: Vec<Vec<Cell>> = out.split_off(top);
        screen.truncate(rows);
        while screen.len() < rows {
            screen.push(vec![Cell::BLANK; cols]);
        }
        let drop = out.len().saturating_sub(SCROLLBACK);
        self.scrollback = out.into_iter().skip(drop).collect();
        self.lines = screen;
        self.cy = cursor.0 - top;
        self.cx = cursor.1;
        self.scrolled = 0;
    }

    fn push_scrollback(&mut self, l: Vec<Cell>) {
        if self.scrollback.len() == SCROLLBACK {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(l);
        self.scrolled += 1;
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.byte(b);
        }
        self.dirty = true;
    }

    fn byte(&mut self, b: u8) {
        match self.state {
            State::Esc => return self.after_esc(b),
            State::Csi => return self.in_csi(b),
            State::Osc => {
                match b {
                    0x07 => self.end_osc(),
                    0x1B => self.state = State::OscEsc,
                    // (the clipboard's text comes this way: up to 1 MiB)
                    _ if self.osc.len() < OSC_MAX => self.osc.push(b),
                    _ => {}
                }
                return;
            }
            State::OscEsc => {
                self.end_osc();
                return;
            }
            State::Charset => {
                self.state = State::Ground;
                return;
            }
            State::Ground => {}
        }
        if !self.utf8.is_empty() {
            if b & 0xC0 == 0x80 {
                self.utf8.push(b);
                let need = match self.utf8[0] {
                    0xF0..=0xF7 => 4,
                    0xE0..=0xEF => 3,
                    _ => 2,
                };
                if self.utf8.len() == need {
                    let c = std::str::from_utf8(&self.utf8).ok().and_then(|s| s.chars().next()).unwrap_or('\u{FFFD}');
                    self.utf8.clear();
                    self.put(c);
                }
                return;
            }
            self.utf8.clear();
            self.put('\u{FFFD}');
        }
        match b {
            0x1B => self.state = State::Esc,
            b'\n' | 0x0B | 0x0C => {
                if self.newline_mode {
                    self.cx = 0;
                }
                self.linefeed();
            }
            b'\r' => {
                self.cx = 0;
                self.wrap_pending = false;
            }
            b'\t' => {
                self.cx = ((self.cx + 8) & !7).min(self.cols - 1);
                self.wrap_pending = false;
            }
            0x08 => {
                if self.wrap_pending {
                    self.wrap_pending = false;
                } else if self.cx > 0 {
                    self.cx -= 1;
                }
            }
            0x07 => self.bell = true,
            0x20..=0x7E => self.put(b as char),
            0xC2..=0xF4 => self.utf8.push(b),
            0x80..=0xFF => self.put('\u{FFFD}'),
            _ => {}
        }
    }

    fn put(&mut self, c: char) {
        let w = crate::wcwidth::wcwidth(c);
        if w < 0 {
            return; // (C1 controls: not shown, as xterm)
        }
        if w == 0 {
            // a combining mark: on the character before the cursor
            let y = self.cy;
            let mut x = if self.wrap_pending { self.cx } else if self.cx > 0 { self.cx - 1 } else { return };
            if self.lines[y][x].ch == CONT && x > 0 {
                x -= 1;
            }
            let cell = &mut self.lines[y][x];
            if cell.mark == '\0' && cell.ch != ' ' {
                cell.mark = c;
            }
            return;
        }
        let wide = w == 2 && self.cols >= 2;
        if self.wrap_pending {
            self.wrap_pending = false;
            if self.autowrap {
                let last = self.cols - 1;
                self.lines[self.cy][last].attr |= WRAPPED;
                self.cx = 0;
                self.linefeed();
            }
        }
        if wide && self.cx + 1 >= self.cols {
            // no room for both halves: the rest of this line a PAD blank,
            // the character on the next (without wrapping: on the last two
            // cells)
            if self.autowrap {
                let last = self.cols - 1;
                let pad = Cell { attr: PAD | WRAPPED, ..self.blank() };
                self.lines[self.cy][last] = pad;
                self.heal(self.cy, last, last + 1);
                self.cx = 0;
                self.linefeed();
            } else {
                self.cx = self.cols - 2;
            }
        }
        let (x, y) = (self.cx, self.cy);
        let cell = Cell { ch: c, mark: '\0', fg: self.fg, bg: self.bg, attr: self.attr | if wide { WIDE } else { 0 } };
        self.lines[y][x] = cell;
        if wide {
            self.lines[y][x + 1] = Cell { ch: CONT, attr: self.attr, ..cell };
        }
        let n = if wide { 2 } else { 1 };
        self.heal(y, x, x + n);
        if self.cx + n >= self.cols {
            self.cx = self.cols - 1;
            self.wrap_pending = true;
        } else {
            self.cx += n;
        }
    }

    fn linefeed(&mut self) {
        self.wrap_pending = false;
        if self.cy == self.bottom {
            self.scroll_up(1);
        } else if self.cy + 1 < self.rows {
            self.cy += 1;
        }
    }

    /// Scroll the region up by n; lines leaving the top of a full-screen
    /// region of the main screen go to the scrollback
    fn scroll_up(&mut self, n: usize) {
        let n = n.min(self.bottom - self.top + 1);
        let keep = self.top == 0 && self.alt_saved.is_none();
        let blank = self.blank();
        for _ in 0..n {
            let l = self.lines.remove(self.top);
            if keep {
                self.push_scrollback(l);
            }
            self.lines.insert(self.bottom, vec![blank; self.cols]);
        }
    }

    fn scroll_down(&mut self, n: usize) {
        let n = n.min(self.bottom - self.top + 1);
        let blank = self.blank();
        for _ in 0..n {
            self.lines.remove(self.bottom);
            self.lines.insert(self.top, vec![blank; self.cols]);
        }
    }

    fn end_osc(&mut self) {
        self.state = State::Ground;
        let s = String::from_utf8_lossy(&self.osc).into_owned();
        self.osc.clear();
        if let Some((n, t)) = s.split_once(';') {
            if n == "0" || n == "2" {
                self.title = t.chars().take(80).collect();
            }
            // OSC 52;TARGETS;BASE64: the clipboard set (Helix's, tmux's,
            // vim's "termcode" clipboard); "?" (asking for it) is not
            // answered: a program may not read what was copied elsewhere
            if n == "52" {
                if let Some((_, data)) = t.split_once(';') {
                    use base64::Engine;
                    if data != "?" {
                        if let Ok(b) = base64::engine::general_purpose::STANDARD.decode(data.trim()) {
                            self.clipboard = Some(String::from_utf8_lossy(&b).into_owned());
                        }
                    }
                }
            }
        }
    }

    fn save_cursor(&mut self) {
        self.saved = Saved { x: self.cx, y: self.cy, fg: self.fg, bg: self.bg, attr: self.attr };
    }

    fn restore_cursor(&mut self) {
        let s = self.saved;
        self.cx = s.x.min(self.cols - 1);
        self.cy = s.y.min(self.rows - 1);
        self.fg = s.fg;
        self.bg = s.bg;
        self.attr = s.attr;
        self.wrap_pending = false;
    }

    fn after_esc(&mut self, b: u8) {
        self.state = State::Ground;
        match b {
            b'[' => {
                self.state = State::Csi;
                self.params.clear();
                self.private = false;
            }
            b']' => {
                self.state = State::Osc;
                self.osc.clear();
            }
            b'(' | b')' | b'*' | b'+' => self.state = State::Charset,
            b'7' => self.save_cursor(),
            b'8' => self.restore_cursor(),
            b'D' => self.linefeed(),
            b'E' => {
                self.cx = 0;
                self.linefeed();
            }
            b'M' => {
                self.wrap_pending = false;
                if self.cy == self.top {
                    self.scroll_down(1);
                } else if self.cy > 0 {
                    self.cy -= 1;
                }
            }
            b'c' => self.reset(),
            _ => {}
        }
    }

    pub fn reset(&mut self) {
        if let Some((main, saved)) = self.alt_saved.take() {
            self.lines = main;
            self.saved = saved;
        }
        self.fg = Color::Default;
        self.bg = Color::Default;
        self.attr = 0;
        self.newline_mode = true;
        self.top = 0;
        self.bottom = self.rows - 1;
        self.autowrap = true;
        self.cursor_visible = true;
        for l in self.lines.iter_mut() {
            l.fill(Cell::BLANK);
        }
        self.cx = 0;
        self.cy = 0;
        self.wrap_pending = false;
    }

    fn in_csi(&mut self, b: u8) {
        match b {
            b'0'..=b'9' => {
                if self.params.is_empty() {
                    self.params.push(0);
                }
                let last = self.params.last_mut().unwrap();
                *last = last.saturating_mul(10).saturating_add((b - b'0') as u32);
            }
            b';' | b':' => {
                if self.params.is_empty() {
                    self.params.push(0);
                }
                if self.params.len() < 32 {
                    self.params.push(0);
                }
            }
            b'?' | b'>' | b'=' => self.private = true,
            0x20..=0x2F => {}
            0x40..=0x7E => {
                self.state = State::Ground;
                self.csi(b);
            }
            _ => self.state = State::Ground,
        }
    }

    /// Parameter i, `default` for a missing or zero one
    fn param(&self, i: usize, default: usize) -> usize {
        match self.params.get(i) {
            Some(&v) if v != 0 => v as usize,
            _ => default,
        }
    }

    fn erase_line(&mut self, y: usize, from: usize, to: usize) {
        let blank = self.blank();
        let to = to.min(self.cols);
        let from = from.min(to);
        for c in &mut self.lines[y][from..to] {
            *c = blank;
        }
        self.heal(y, from, to);
    }

    fn csi(&mut self, cmd: u8) {
        let n = self.param(0, 1);
        let (cols, rows) = (self.cols, self.rows);
        if self.private {
            if cmd == b'h' || cmd == b'l' {
                let on = cmd == b'h';
                for p in self.params.clone() {
                    match p {
                        25 => self.cursor_visible = on,
                        7 => self.autowrap = on,
                        47 | 1047 | 1049 => self.alternate_screen(on),
                        _ => {}
                    }
                }
            } else if cmd == b'c' {
                self.replies.extend_from_slice(b"\x1b[>0;10;1c");
            }
            return;
        }
        self.wrap_pending = false;
        match cmd {
            b'h' | b'l' => {
                if self.params.contains(&20) {
                    self.newline_mode = cmd == b'h';
                }
            }
            b'A' => {
                let floor = if self.cy >= self.top { self.top } else { 0 };
                self.cy = self.cy.saturating_sub(n).max(floor);
            }
            b'B' | b'e' => {
                let ceil = if self.cy <= self.bottom { self.bottom } else { rows - 1 };
                self.cy = (self.cy + n).min(ceil);
            }
            b'C' | b'a' => self.cx = (self.cx + n).min(cols - 1),
            b'D' => self.cx = self.cx.saturating_sub(n),
            b'E' => {
                self.cy = (self.cy + n).min(rows - 1);
                self.cx = 0;
            }
            b'F' => {
                self.cy = self.cy.saturating_sub(n);
                self.cx = 0;
            }
            b'G' | b'`' => self.cx = (n - 1).min(cols - 1),
            b'd' => self.cy = (n - 1).min(rows - 1),
            b'H' | b'f' => {
                self.cy = (self.param(0, 1) - 1).min(rows - 1);
                self.cx = (self.param(1, 1) - 1).min(cols - 1);
            }
            b'J' => match self.param(0, 0) {
                0 => {
                    self.erase_line(self.cy, self.cx, cols);
                    for y in self.cy + 1..rows {
                        self.erase_line(y, 0, cols);
                    }
                }
                1 => {
                    for y in 0..self.cy {
                        self.erase_line(y, 0, cols);
                    }
                    self.erase_line(self.cy, 0, self.cx + 1);
                }
                2 => {
                    for y in 0..rows {
                        self.erase_line(y, 0, cols);
                    }
                }
                3 => self.scrollback.clear(),
                _ => {}
            },
            b'K' => match self.param(0, 0) {
                0 => self.erase_line(self.cy, self.cx, cols),
                1 => self.erase_line(self.cy, 0, self.cx + 1),
                2 => self.erase_line(self.cy, 0, cols),
                _ => {}
            },
            b'X' => self.erase_line(self.cy, self.cx, self.cx + n),
            b'L' | b'M' => {
                if self.cy >= self.top && self.cy <= self.bottom {
                    let saved_top = self.top;
                    self.top = self.cy;
                    if cmd == b'L' {
                        self.scroll_down(n);
                    } else {
                        // Deleted lines are not kept
                        let n = n.min(self.bottom - self.top + 1);
                        let blank = self.blank();
                        for _ in 0..n {
                            self.lines.remove(self.top);
                            self.lines.insert(self.bottom, vec![blank; self.cols]);
                        }
                    }
                    self.top = saved_top;
                    self.cx = 0;
                }
            }
            b'@' | b'P' => {
                let x = self.cx;
                let n = n.min(cols - x);
                let blank = self.blank();
                let line = &mut self.lines[self.cy];
                if cmd == b'@' {
                    line.copy_within(x..cols - n, x + n);
                    for c in &mut line[x..x + n] {
                        *c = blank;
                    }
                } else {
                    line.copy_within(x + n..cols, x);
                    for c in &mut line[cols - n..cols] {
                        *c = blank;
                    }
                }
                let y = self.cy;
                self.heal(y, 0, cols);
            }
            b'S' => self.scroll_up(n),
            b'T' => self.scroll_down(n),
            b'r' => {
                let top = self.param(0, 1) - 1;
                let bottom = self.param(1, rows).min(rows) - 1;
                if top < bottom {
                    self.top = top;
                    self.bottom = bottom;
                    self.cx = 0;
                    self.cy = 0;
                }
            }
            b's' => self.save_cursor(),
            b'u' => self.restore_cursor(),
            b'm' => self.sgr(),
            b'n' => match self.param(0, 0) {
                5 => self.replies.extend_from_slice(b"\x1b[0n"),
                6 => {
                    let r = format!("\x1b[{};{}R", self.cy + 1, self.cx + 1);
                    self.replies.extend_from_slice(r.as_bytes());
                }
                _ => {}
            },
            b'c' => self.replies.extend_from_slice(b"\x1b[?1;2c"),
            _ => {}
        }
    }

    fn sgr(&mut self) {
        if self.params.is_empty() {
            self.fg = Color::Default;
            self.bg = Color::Default;
            self.attr = 0;
            return;
        }
        let p = self.params.clone();
        let get = |k: usize| p.get(k).copied().unwrap_or(0);
        let mut i = 0;
        while i < p.len() {
            let v = p[i];
            match v {
                0 => {
                    self.fg = Color::Default;
                    self.bg = Color::Default;
                    self.attr = 0;
                }
                1 => self.attr |= BOLD,
                2 => self.attr |= DIM,
                4 => self.attr |= UNDERLINE,
                7 => self.attr |= REVERSE,
                21 | 22 => self.attr &= !(BOLD | DIM),
                24 => self.attr &= !UNDERLINE,
                27 => self.attr &= !REVERSE,
                30..=37 => self.fg = Color::Index((v - 30) as u8),
                39 => self.fg = Color::Default,
                40..=47 => self.bg = Color::Index((v - 40) as u8),
                49 => self.bg = Color::Default,
                90..=97 => self.fg = Color::Index((v - 90 + 8) as u8),
                100..=107 => self.bg = Color::Index((v - 100 + 8) as u8),
                38 | 48 => {
                    let c = match get(i + 1) {
                        5 => {
                            let c = Color::Index(get(i + 2).min(255) as u8);
                            i += 2;
                            Some(c)
                        }
                        2 => {
                            let (r, g, b) = (get(i + 2).min(255), get(i + 3).min(255), get(i + 4).min(255));
                            i += 4;
                            Some(Color::Rgb(r << 16 | g << 8 | b))
                        }
                        _ => None,
                    };
                    if let Some(c) = c {
                        if v == 38 {
                            self.fg = c;
                        } else {
                            self.bg = c;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn alternate_screen(&mut self, on: bool) {
        if on && self.alt_saved.is_none() {
            self.save_cursor();
            let blank = vec![vec![Cell::BLANK; self.cols]; self.rows];
            let main = std::mem::replace(&mut self.lines, blank);
            self.alt_saved = Some((main, self.saved));
        } else if !on {
            if let Some((main, saved)) = self.alt_saved.take() {
                self.lines = main;
                self.saved = saved;
                self.restore_cursor();
            }
        }
    }

    /// The text of the whole lines from..=to of the scrollback followed by
    /// the screen (line numbers counted from the oldest), columns c0 of the
    /// first to c1 of the last; trailing blanks of each line dropped
    pub fn text(&self, from: (usize, usize), to: (usize, usize)) -> String {
        let mut out = String::new();
        for l in from.0..=to.0 {
            let Some(line) = self.line(l) else { break };
            let a = if l == from.0 { from.1 } else { 0 };
            let b = if l == to.0 { (to.1 + 1).min(line.len()) } else { line.len() };
            let mut s = String::new();
            for c in &line[a.min(b)..b] {
                if c.ch == CONT || c.attr & PAD != 0 {
                    continue;
                }
                s.push(c.ch);
                if c.mark != '\0' {
                    s.push(c.mark);
                }
            }
            out.push_str(s.trim_end());
            if l != to.0 {
                out.push('\n');
            }
        }
        out
    }

    /// Line l of the scrollback followed by the screen
    pub fn line(&self, l: usize) -> Option<&Vec<Cell>> {
        if l < self.scrollback.len() {
            self.scrollback.get(l)
        } else {
            self.lines.get(l - self.scrollback.len())
        }
    }
}

/// The xterm palette in Dracula's colours (0-15), the 6x6x6 cube and the
/// grey ramp
pub fn palette(i: u8) -> u32 {
    const ANSI16: [u32; 16] = [
        0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2,
        0x6272A4, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
    ];
    match i {
        0..=15 => ANSI16[i as usize],
        16..=231 => {
            let n = (i - 16) as u32;
            let level = |v: u32| if v == 0 { 0 } else { 55 + v * 40 };
            level(n / 36) << 16 | level(n / 6 % 6) << 8 | level(n % 6)
        }
        _ => {
            let v = 8 + (i as u32 - 232) * 10;
            v << 16 | v << 8 | v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(t: &Term, y: usize) -> String {
        t.lines[y].iter().map(|c| c.ch).collect::<String>().trim_end().to_string()
    }

    #[test]
    fn text_and_newlines() {
        let mut t = Term::new(10, 3);
        t.feed(b"ab\ncd\r\nef");
        assert_eq!(row(&t, 0), "ab");
        assert_eq!(row(&t, 1), "cd");
        assert_eq!(row(&t, 2), "ef");
        t.feed(b"\nxyz");
        assert_eq!(row(&t, 2), "xyz");
        assert_eq!(t.scrollback.len(), 1);
    }

    #[test]
    fn wrap_and_erase() {
        let mut t = Term::new(4, 2);
        t.feed(b"abcdef");
        assert_eq!(row(&t, 0), "abcd");
        assert_eq!(row(&t, 1), "ef");
        t.feed(b"\x1b[1;2H\x1b[K");
        assert_eq!(row(&t, 0), "a");
        t.feed(b"\x1b[2J");
        assert_eq!(row(&t, 1), "");
    }

    #[test]
    fn colours_and_utf8() {
        let mut t = Term::new(10, 2);
        t.feed("\x1b[1;31mé\x1b[38;2;1;2;3mx\x1b[0m".as_bytes());
        assert_eq!(t.lines[0][0].ch, 'é');
        assert_eq!(t.lines[0][0].fg, Color::Index(1));
        assert_eq!(t.lines[0][0].attr, BOLD);
        assert_eq!(t.lines[0][1].fg, Color::Rgb(0x010203));
    }

    #[test]
    fn alternate_screen_and_title() {
        let mut t = Term::new(10, 2);
        t.feed(b"main\x1b[?1049h\x1b[HALT\x1b]0;hello\x07");
        assert_eq!(row(&t, 0), "ALT");
        assert_eq!(t.title, "hello");
        t.feed(b"\x1b[?1049l");
        assert_eq!(row(&t, 0), "main");
    }

    #[test]
    fn clipboard_by_osc52() {
        let mut t = Term::new(10, 2);
        // "hello, helix" in base64, ended by BEL; then by ESC backslash
        t.feed(b"\x1b]52;c;aGVsbG8sIGhlbGl4\x07");
        assert_eq!(t.clipboard.take().as_deref(), Some("hello, helix"));
        t.feed(b"\x1b]52;c;b3RoZXI=\x1b\\");
        assert_eq!(t.clipboard.take().as_deref(), Some("other"));
        // Asking for the clipboard is not answered
        t.feed(b"\x1b]52;c;?\x07");
        assert!(t.clipboard.is_none() && t.replies.is_empty());
        assert_eq!(row(&t, 0), "");
    }

    #[test]
    fn resize_keeps_cursor_line() {
        let mut t = Term::new(10, 4);
        t.feed(b"1\n2\n3\n4");
        t.resize(5, 2);
        assert_eq!(row(&t, 1), "4");
        assert_eq!(t.cy, 1);
        assert_eq!(t.scrollback.len(), 2);
    }

    #[test]
    fn wide_characters() {
        let mut t = Term::new(5, 3);
        t.feed("a中b".as_bytes());
        assert_eq!(t.lines[0][1].ch, '中');
        assert_eq!(t.lines[0][1].attr & WIDE, WIDE);
        assert_eq!(t.lines[0][2].ch, CONT);
        assert_eq!(t.lines[0][3].ch, 'b');
        assert_eq!(t.cx, 4);
        // one that does not fit at the end goes to the next line
        t.feed("文".as_bytes());
        assert_eq!(t.lines[0][4].attr & PAD, PAD);
        assert_eq!(t.lines[1][0].ch, '文');
        assert_eq!(t.cx, 2);
        assert_eq!(t.text((0, 0), (1, 4)), "a中b\n文");
        // writing over a half clears the other
        t.feed(b"\x1b[1;3HX");
        assert_eq!(t.lines[0][1].ch, ' ');
        assert_eq!(t.lines[0][2].ch, 'X');
        t.feed("\x1b[2;1H字\x1b[2;1H\x1b[K".as_bytes());
        assert_eq!(t.lines[1][1].ch, ' ');
        // erasing from its second half erases it all
        t.feed("\x1b[3;1H字\x1b[3;2H\x1b[K".as_bytes());
        assert_eq!(t.lines[2][0].ch, ' ');
    }

    #[test]
    fn combining_marks() {
        let mut t = Term::new(10, 2);
        t.feed("e\u{301}x".as_bytes());
        assert_eq!(t.lines[0][0].ch, 'e');
        assert_eq!(t.lines[0][0].mark, '\u{301}');
        assert_eq!(t.lines[0][1].ch, 'x');
        assert_eq!(t.text((0, 0), (0, 9)), "e\u{301}x");
    }

    #[test]
    fn wide_rewrap() {
        let mut t = Term::new(6, 3);
        t.feed("ab中文".as_bytes());
        // at 5 columns 文 does not fit after ab中: it goes on to the next row
        t.resize(5, 3);
        let all: String = t.text((0, 0), (t.scrollback.len() + 2, 4));
        assert_eq!(all.replace('\n', ""), "ab中文");
        // and at 6 again, one row
        t.resize(6, 3);
        assert_eq!(t.lines[0][4].ch, '文');
    }

    #[test]
    fn cursor_report() {
        let mut t = Term::new(10, 4);
        t.feed(b"\x1b[3;5H\x1b[6n");
        assert_eq!(t.replies, b"\x1b[3;5R");
    }
}
