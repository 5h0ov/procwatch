//! A grid of character cells a frame is drawn into, then sent to the terminal in one write, so
//! the screen never shows half a frame (no flicker) and boxes can be drawn over the table.
use crate::format::char_width;
use std::fmt::Write;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Style {
    /// A colour of the terminal's 256-colour palette; `None` is the terminal's own text colour.
    pub fg: Option<u8>,
    pub bold: bool,
    pub dim: bool,
    pub reverse: bool,
}

impl Style {
    pub const PLAIN: Style = Style { fg: None, bold: false, dim: false, reverse: false };

    pub const fn fg(c: u8) -> Style {
        Style { fg: Some(c), bold: false, dim: false, reverse: false }
    }
    pub const fn bold(self) -> Style {
        Style { bold: true, ..self }
    }
    pub const fn dim(self) -> Style {
        Style { dim: true, ..self }
    }
}

/// `'\0'` marks the right half of a wide character drawn in the cell before it.
#[derive(Clone, Copy)]
struct Cell {
    ch: char,
    st: Style,
}

pub struct Canvas {
    pub w: usize,
    pub h: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Canvas { w, h, cells: vec![Cell { ch: ' ', st: Style::PLAIN }; w * h] }
    }

    fn set(&mut self, x: usize, y: usize, ch: char, st: Style) {
        let i = y * self.w + x;
        // Overwriting half of a wide character blanks its other half, or the row would shift.
        if self.cells[i].ch == '\0' && x > 0 {
            self.cells[i - 1].ch = ' ';
        }
        if x + 1 < self.w && self.cells[i + 1].ch == '\0' {
            self.cells[i + 1].ch = ' ';
        }
        self.cells[i] = Cell { ch, st };
    }

    /// Writes `s` from column `x` of row `y`, at most `max` columns; returns the columns used.
    pub fn text(&mut self, x: usize, y: usize, s: &str, st: Style, max: usize) -> usize {
        if y >= self.h || x >= self.w {
            return 0;
        }
        let end = (x + max).min(self.w);
        let mut cx = x;
        for c in s.chars() {
            let cw = char_width(c);
            if cw == 0 {
                continue;
            }
            if cx + cw > end {
                break;
            }
            self.set(cx, y, c, st);
            if cw == 2 {
                self.set(cx + 1, y, '\0', st);
            }
            cx += cw;
        }
        cx - x
    }

    /// Blanks a rectangle (under a box drawn over the table).
    pub fn clear(&mut self, x: usize, y: usize, w: usize, h: usize) {
        for yy in y..(y + h).min(self.h) {
            for xx in x..(x + w).min(self.w) {
                self.set(xx, yy, ' ', Style::PLAIN);
            }
        }
    }

    /// Changes the style of a run of cells, keeping their text (the selected row).
    pub fn restyle(&mut self, x: usize, y: usize, w: usize, f: impl Fn(Style) -> Style) {
        if y >= self.h {
            return;
        }
        for xx in x..(x + w).min(self.w) {
            let c = &mut self.cells[y * self.w + xx];
            c.st = f(c.st);
        }
    }

    /// A rounded box with `title` in its top edge (in `title_st`). Needs at least 2×2.
    pub fn frame(&mut self, (x, y, w, h): (usize, usize, usize, usize), title: &str, st: Style, title_st: Style) {
        if w < 2 || h < 2 || x + w > self.w || y + h > self.h {
            return;
        }
        let (r, b) = (x + w - 1, y + h - 1);
        for xx in x + 1..r {
            self.set(xx, y, '─', st);
            self.set(xx, b, '─', st);
        }
        for yy in y + 1..b {
            self.set(x, yy, '│', st);
            self.set(r, yy, '│', st);
        }
        self.set(x, y, '╭', st);
        self.set(r, y, '╮', st);
        self.set(x, b, '╰', st);
        self.set(r, b, '╯', st);
        if !title.is_empty() && w > 6 {
            self.text(x + 2, y, &format!(" {title} "), title_st, w - 4);
        }
    }

    /// The whole frame as one string: each row placed with a cursor move (no reliance on line
    /// wrapping), styles only where they change, inside a synchronized update where supported.
    pub fn render(&self, color: bool) -> String {
        let mut out = String::with_capacity(self.w * self.h * 3 + 64);
        out.push_str("\x1b[?2026h");
        for y in 0..self.h {
            let _ = write!(out, "\x1b[{};1H", y + 1);
            let mut cur: Option<Style> = None;
            for c in &self.cells[y * self.w..(y + 1) * self.w] {
                if c.ch == '\0' {
                    continue;
                }
                if cur != Some(c.st) {
                    sgr(&mut out, c.st, color);
                    cur = Some(c.st);
                }
                out.push(c.ch);
            }
        }
        out.push_str("\x1b[0m\x1b[?2026l");
        out
    }

    /// One row's text, for tests.
    #[cfg(test)]
    pub fn row(&self, y: usize) -> String {
        self.cells[y * self.w..(y + 1) * self.w].iter().filter(|c| c.ch != '\0').map(|c| c.ch).collect()
    }
}

fn sgr(out: &mut String, st: Style, color: bool) {
    out.push_str("\x1b[0");
    if st.bold {
        out.push_str(";1");
    }
    if st.dim {
        out.push_str(";2");
    }
    if st.reverse {
        out.push_str(";7");
    }
    if let (true, Some(c)) = (color, st.fg) {
        let _ = write!(out, ";38;5;{c}");
    }
    out.push('m');
}
