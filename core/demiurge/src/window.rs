// The window a program of DEMIURGE's draws for itself, GNOSIS's and
// DEMIURGE Settings': What the two are made of, so that they look and
// answer alike. A strip across the top, the lights in it where the window
// draws its own bar; a side down the left, its rows under labels; rows that
// lie on a bar where they are chosen and are ringed where the keys are; a
// field typed in; a scroller; a sheet a question is asked on; and the menus
// hung from the window. The colours and the font are the config's, the
// ones the bar and its menus are drawn in. Plain Cairo and Pango over
// torrentius, with no display protocol: The program's binary puts the
// window on the screen.

use std::ops::Range;
use std::time::Duration;

use crate::config::Config;
use crate::menu::{self, Item, Menu};
use crate::titlebar;
use crate::torrentius;

/// The rounding of the window's corners while it draws its own lights.
pub const CORNER_R: f64 = 10.0;
/// The margin outside the window its edges are resized by, while it draws
/// its own lights and does not fill its place: Part of its surface, with
/// nothing drawn in it, so that the scroller keeps the window's own edge.
pub const EDGE: f64 = 6.0;
// How near a corner a point of the margin resizes the window by the
// corner.
const EDGE_CORNER: f64 = 20.0;
/// The rows a notch of the wheel moves the list.
pub const WHEEL_ROWS: i32 = 3;

pub const STRIP_H: f64 = 46.0;
pub const SIDE_W: f64 = 190.0;
/// The room above a label of the side.
pub const SIDE_TOP: f64 = 8.0;
/// A row's height over its text's, halved.
pub const ROW_PAD: f64 = 5.0;
/// The room at the window's sides and between the strip's parts.
pub const PAD: f64 = 12.0;
/// A cell's text from its column's edges.
pub const CELL: f64 = 10.0;
/// What is typed over where it is drawn is in a field this much wider than
/// its text on either side and this much lower than its row.
pub const TYPED_PAD: f64 = 4.0;
pub const TYPED_INSET: f64 = 2.0;
// That field's corners.
const TYPED_R: f64 = 4.0;
/// The box a press on back, forward or up falls in, and the gap between two.
pub const BUTTON: f64 = 28.0;
pub const BUTTON_GAP: f64 = 2.0;
pub const FIELD_H: f64 = 28.0;
pub const FIELD_R: f64 = 7.0;
/// A crumb's name from its edges, and the room between two crumbs, where a
/// chevron is.
pub const CRUMB_PAD: f64 = 5.0;
pub const CRUMB_GAP: f64 = 12.0;
/// The bar a chosen row lies on: Its inset from the list's sides and its
/// rounding, the menus' own.
pub const BAR_INSET: f64 = 6.0;
pub const BAR_R: f64 = 5.0;
/// The list's scroller, its room at the list's right, and the lane down
/// the list's right a press in is the scroller's.
pub const SCROLLER_W: f64 = 4.0;
pub const SCROLLER_ROOM: f64 = 8.0;
pub const SCROLLER_LANE: f64 = 12.0;
// The scroller is never shorter than this, and keeps this far from the
// list's ends.
const SCROLLER_LEAST: f64 = 24.0;
const SCROLLER_END: f64 = 4.0;
// The sheet a question is asked on: Its width at most, the corners of its
// foot, the room between its two lines, and its answers, each as high, at
// least as wide and with as much room beside its word as this, with this
// much between two.
const SHEET_W: f64 = 440.0;
const SHEET_R: f64 = 10.0;
const SHEET_LINES: f64 = 4.0;
/// An answer's height.
pub const ANSWER_H: f64 = 28.0;
const ANSWER_LEAST: f64 = 76.0;
const ANSWER_PAD: f64 = 14.0;
const ANSWER_GAP: f64 = 8.0;
/// A name typed toward is begun again after this long without a key.
pub const SEEK_PAUSE: Duration = Duration::from_millis(1000);
/// Two presses in one place this close together are one double press.
pub const DOUBLE_PRESS: Duration = Duration::from_millis(400);
/// Text on a chosen row's bar.
pub const ON_BAR: Rgb = (0.97, 0.97, 0.97);

/// The keysyms a window answers.
pub mod sym {
    pub const UP: u32 = 0xff52;
    pub const DOWN: u32 = 0xff54;
    pub const LEFT: u32 = 0xff51;
    pub const RIGHT: u32 = 0xff53;
    pub const PAGE_UP: u32 = 0xff55;
    pub const PAGE_DOWN: u32 = 0xff56;
    pub const HOME: u32 = 0xff50;
    pub const END: u32 = 0xff57;
    pub const RETURN: u32 = 0xff0d;
    pub const KP_ENTER: u32 = 0xff8d;
    pub const BACKSPACE: u32 = 0xff08;
    pub const DELETE: u32 = 0xffff;
    pub const ESCAPE: u32 = 0xff1b;
    pub const SPACE: u32 = 0x20;
    pub const TAB: u32 = 0xff09;
    pub const BACK_TAB: u32 = 0xfe20;
    pub const F2: u32 = 0xffbf;
    pub const F3: u32 = 0xffc0;
    pub const F4: u32 = 0xffc1;
    pub const F5: u32 = 0xffc2;
    pub const F10: u32 = 0xffc7;
    pub const MENU: u32 = 0xff67;
}

pub type Rgb = (f64, f64, f64);

/// The colours and the font a window is drawn in.
pub struct Theme {
    pub bg: Rgb,
    pub fg: Rgb,
    pub accent: Rgb,
    pub font: String,
}

impl Theme {
    /// The bar's ground and ink, the desktop's accent and its font.
    pub fn of(config: &Config) -> Self {
        Self {
            bg: torrentius::parse_hex(&config.bar.bg),
            fg: torrentius::parse_hex(&config.bar.fg),
            accent: torrentius::parse_hex(&config.appearance.accent),
            font: config.font.default.clone(),
        }
    }
}

/// The modifiers held with a key or a press.
#[derive(Clone, Copy, Default, Debug)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// A side of the window, or a corner of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// The side or the corner of a window `width` by `height` that a point in
/// the margin outside it resizes it by; none for a point of the window or
/// one farther from it than the margin is wide.
pub fn edge(width: f64, height: f64, x: f64, y: f64) -> Option<Edge> {
    let (w, h) = (width, height);
    let within = |at: f64, size: f64| (0.0..size).contains(&at);
    if (within(x, w) && within(y, h)) || !within(x + EDGE, w + 2.0 * EDGE) || !within(y + EDGE, h + 2.0 * EDGE) {
        return None;
    }
    let (left, right) = (x < EDGE_CORNER, x >= w - EDGE_CORNER);
    let (top, bottom) = (y < EDGE_CORNER, y >= h - EDGE_CORNER);
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => Edge::TopLeft,
        (true, _, _, true) => Edge::TopRight,
        (_, true, true, _) => Edge::BottomLeft,
        (_, true, _, true) => Edge::BottomRight,
        _ if y < 0.0 => Edge::Top,
        _ if y >= h => Edge::Bottom,
        _ if x < 0.0 => Edge::Left,
        _ => Edge::Right,
    })
}

/// A layout for text in a window's font, as the bar and the menus set theirs.
pub fn text_layout(cr: &cairo::Context, font: &str) -> Result<pango::Layout, String> {
    let options = torrentius::make_font_options()?;
    cr.set_font_options(&options);
    let layout = pangocairo::functions::create_layout(cr);
    layout.set_font_description(Some(&pango::FontDescription::from_string(font)));
    pangocairo::functions::context_set_font_options(&layout.context(), Some(&options));
    Ok(layout)
}

pub fn ink(cr: &cairo::Context, colour: Rgb, alpha: f64) {
    cr.set_source_rgba(colour.0, colour.1, colour.2, alpha);
}

/// A colour `part` of the way from one to another.
pub fn mix(from: Rgb, to: Rgb, part: f64) -> Rgb {
    let at = |from: f64, to: f64| from + (to - from) * part;
    (at(from.0, to.0), at(from.1, to.1), at(from.2, to.2))
}

/// A line of text from `x`, its middle on the line `mid`, in no more room
/// than `room`: Cut where it is longer, and set to a side of that room.
#[allow(clippy::too_many_arguments)]
pub fn show(cr: &cairo::Context, layout: &pango::Layout, text: &str, x: f64, mid: f64, room: f64, cut: pango::EllipsizeMode, align: pango::Alignment) {
    if room < 1.0 || text.is_empty() {
        layout.set_text("");
        return;
    }
    layout.set_width((room * pango::SCALE as f64) as i32);
    layout.set_ellipsize(cut);
    layout.set_alignment(align);
    layout.set_text(text);
    let (_, text_h) = layout.pixel_size();
    cr.move_to(x, (mid - text_h as f64 / 2.0).round());
    pangocairo::functions::show_layout(cr, layout);
}

pub enum Toward {
    Left,
    Right,
    Up,
    Down,
}

/// An arrowhead of two strokes about a point, `reach` to each side.
pub fn chevron(cr: &cairo::Context, x: f64, y: f64, reach: f64, toward: Toward) {
    let half = reach / 2.0;
    let points = match toward {
        Toward::Left => [(half, -reach), (-half, 0.0), (half, reach)],
        Toward::Right => [(-half, -reach), (half, 0.0), (-half, reach)],
        Toward::Up => [(-reach, half), (0.0, -half), (reach, half)],
        Toward::Down => [(-reach, -half), (0.0, half), (reach, -half)],
    };
    cr.new_path();
    for (dx, dy) in points {
        cr.line_to(x + dx, y + dy);
    }
    cr.set_line_width(1.8);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    let _ = cr.stroke();
}

/// A line between two parts of the window.
pub fn line(cr: &cairo::Context, theme: &Theme, x: f64, y: f64, w: f64, h: f64) {
    ink(cr, theme.fg, 0.12);
    cr.rectangle(x, y, w, h);
    let _ = cr.fill();
}

/// A field while it is typed in: Which of the window's it is, as the
/// window tells its own apart, and its text.
pub struct Field<W> {
    pub which: W,
    pub text: String,
    /// The caret, as a byte of the text.
    pub caret: usize,
    /// Where what is selected began; the caret is its other end, and
    /// nothing is selected while the two are one.
    pub anchor: usize,
}

impl<W> Field<W> {
    /// `text` to type over, all of it selected: What is typed takes its
    /// place.
    pub fn over(which: W, text: String) -> Self {
        Self { which, caret: text.len(), anchor: 0, text }
    }

    pub fn selected(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    /// What is selected taken out of the text: Whether anything was.
    pub fn cut(&mut self) -> bool {
        let selected = self.selected();
        self.caret = selected.start;
        self.anchor = selected.start;
        let any = !selected.is_empty();
        self.text.replace_range(selected, "");
        any
    }

    /// A key typed into the field: Whether it changed the text, or none
    /// where the key is not the field's. With Shift the caret's keys select
    /// from where it was; without, they let what is selected go, Left and
    /// Right to the end of it they point at.
    pub fn typed(&mut self, sym: u32, text: &str, mods: Mods) -> Option<bool> {
        let before = self.text[..self.caret].chars().next_back().map(char::len_utf8);
        let after = self.text[self.caret..].chars().next().map(char::len_utf8);
        let selected = self.selected();
        let to = match sym {
            sym::BACKSPACE | sym::DELETE if !selected.is_empty() => return Some(self.cut()),
            sym::BACKSPACE => {
                let len = before?;
                self.text.replace_range(self.caret - len..self.caret, "");
                self.caret -= len;
                self.anchor = self.caret;
                return Some(true);
            }
            sym::DELETE => {
                let len = after?;
                self.text.replace_range(self.caret..self.caret + len, "");
                return Some(true);
            }
            // With Ctrl the caret goes a word: To where the one it is in or
            // after begins, or to where the next does.
            sym::LEFT if mods.ctrl => {
                let before = self.text[..self.caret].trim_end_matches(|c: char| !c.is_alphanumeric());
                before.char_indices().rev().take_while(|&(_, c)| c.is_alphanumeric()).last().map_or(0, |(at, _)| at)
            }
            sym::RIGHT if mods.ctrl => {
                let after = &self.text[self.caret..];
                let rest = after.trim_start_matches(char::is_alphanumeric).trim_start_matches(|c: char| !c.is_alphanumeric());
                self.text.len() - rest.len()
            }
            sym::LEFT if !mods.shift && !selected.is_empty() => selected.start,
            sym::RIGHT if !mods.shift && !selected.is_empty() => selected.end,
            sym::LEFT => self.caret - before.unwrap_or(0),
            sym::RIGHT => self.caret + after.unwrap_or(0),
            sym::HOME => 0,
            sym::END => self.text.len(),
            _ if mods.ctrl && sym | 0x20 == 'a' as u32 => {
                self.select_all();
                return Some(false);
            }
            _ if !mods.ctrl && !mods.alt && !text.is_empty() && !text.chars().any(char::is_control) => {
                self.cut();
                self.text.insert_str(self.caret, text);
                self.caret += text.len();
                self.anchor = self.caret;
                return Some(true);
            }
            _ => return None,
        };
        self.caret = to;
        if !mods.shift {
            self.anchor = to;
        }
        Some(false)
    }

    /// The clipboard's text put in place of what is selected: Its first
    /// line, and whether it had one.
    pub fn paste(&mut self, text: &str) -> bool {
        let line: String = text.lines().next().unwrap_or_default().chars().filter(|c| !c.is_control()).collect();
        if line.is_empty() {
            return false;
        }
        self.cut();
        self.text.insert_str(self.caret, &line);
        self.caret += line.len();
        self.anchor = self.caret;
        true
    }

    /// The byte of the text that a point `x` across the window is at, the
    /// text beginning at `left` with `room`. The text is where it is drawn:
    /// Moved left as far as keeps the caret in the field.
    pub fn at(&self, measure: &pango::Layout, left: f64, room: f64, x: f64) -> usize {
        let scale = pango::SCALE as f64;
        measure.set_text(&self.text);
        let caret = measure.index_to_pos(self.caret as i32).x() as f64 / scale;
        let from = left - (caret - room + 1.0).max(0.0);
        let (_, index, trailing) = measure.xy_to_index(((x - from) * scale) as i32, 0);
        let at = (index.max(0) as usize).min(self.text.len());
        at + self.text[at..].chars().take(trailing.max(0) as usize).map(char::len_utf8).sum::<usize>()
    }

    /// The text from `x` in `room`: Drawn whole and moved left as far as
    /// keeps the caret in the field, what is selected of it on the accent,
    /// and the caret.
    pub fn draw(&self, cr: &cairo::Context, layout: &pango::Layout, theme: &Theme, x: f64, room: f64, mid: f64) {
        layout.set_width(-1);
        layout.set_text(&self.text);
        let across = |byte: usize| layout.index_to_pos(byte as i32).x() as f64 / pango::SCALE as f64;
        let caret = across(self.caret);
        let text_h = layout.pixel_size().1 as f64;
        let from = x - (caret - room + 1.0).max(0.0);
        let selected = self.selected();
        if !selected.is_empty() {
            let (start, end) = (across(selected.start), across(selected.end));
            ink(cr, theme.accent, 0.45);
            cr.rectangle((from + start).round(), mid - text_h / 2.0, (end - start).round(), text_h);
            let _ = cr.fill();
        }
        ink(cr, theme.fg, 1.0);
        cr.move_to(from, (mid - text_h / 2.0).round());
        pangocairo::functions::show_layout(cr, layout);
        cr.rectangle((from + caret).round(), mid - text_h / 2.0, 1.0, text_h);
        let _ = cr.fill();
    }

    /// The field drawn over a row, where what it types over was: A box
    /// from `x` and `w` wide in the row at `y`, edged in the accent, and
    /// its text in it.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_over(&self, cr: &cairo::Context, layout: &pango::Layout, theme: &Theme, x: f64, y: f64, w: f64, row_h: f64) {
        torrentius::rounded_rect(cr, x, y + TYPED_INSET, w, row_h - 2.0 * TYPED_INSET, TYPED_R);
        ink(cr, theme.bg, 1.0);
        let _ = cr.fill_preserve();
        cr.set_line_width(1.0);
        ink(cr, theme.accent, 1.0);
        let _ = cr.stroke();
        let _ = cr.save();
        cr.rectangle(x + TYPED_PAD, y, w - 2.0 * TYPED_PAD, row_h);
        cr.clip();
        self.draw(cr, layout, theme, x + TYPED_PAD, w - 2.0 * TYPED_PAD, y + row_h / 2.0);
        let _ = cr.restore();
    }
}

/// The types the text of a field is offered in on the clipboard, and read
/// in where another program offers one: The first of them it does.
pub const TEXTS: [&str; 4] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING"];

/// The type to read text in, of those another program offers; None where
/// it offers none of them.
pub fn text_type(offered: &[String]) -> Option<&'static str> {
    TEXTS.into_iter().find(|mime| offered.iter().any(|offered| offered == mime))
}

/// The strip's ground across the top of a window `width` wide, and the
/// lights in it where the window draws its own bar.
pub fn strip(cr: &cairo::Context, theme: &Theme, width: f64, framed: bool, focused: bool) {
    ink(cr, mix(theme.bg, theme.fg, 0.07), 1.0);
    cr.rectangle(0.0, 0.0, width, STRIP_H);
    let _ = cr.fill();
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.25);
    cr.rectangle(0.0, STRIP_H - 1.0, width, 1.0);
    let _ = cr.fill();
    if !framed {
        titlebar::draw_lights(cr, STRIP_H / 2.0, focused);
    }
}

/// The left edges of the strip's buttons, back, forward and up: After the
/// lights, where the window draws them.
pub fn buttons(framed: bool) -> [f64; 3] {
    let lead = if framed { PAD } else { titlebar::LIGHTS_W + 4.0 };
    [0.0, 1.0, 2.0].map(|n| lead + n * (BUTTON + BUTTON_GAP))
}

/// Those buttons drawn, each dim where it has nowhere to go.
pub fn draw_buttons(cr: &cairo::Context, theme: &Theme, framed: bool, can: [bool; 3]) {
    for ((left, can), toward) in buttons(framed).into_iter().zip(can).zip([Toward::Left, Toward::Right, Toward::Up]) {
        ink(cr, theme.fg, if can { 0.9 } else { 0.28 });
        chevron(cr, left + BUTTON / 2.0, STRIP_H / 2.0, 5.0, toward);
    }
}

/// The box of a field of the strip, from `left` and `w` wide: Edged in
/// the accent while it is typed in.
pub fn field_box(cr: &cairo::Context, theme: &Theme, left: f64, w: f64, typed: bool) {
    torrentius::rounded_rect(cr, left, STRIP_H / 2.0 - FIELD_H / 2.0, w, FIELD_H, FIELD_R);
    ink(cr, theme.bg, 1.0);
    let _ = cr.fill_preserve();
    cr.set_line_width(1.0);
    if typed { ink(cr, theme.accent, 1.0) } else { ink(cr, theme.fg, 0.14) }
    let _ = cr.stroke();
}

/// Where the crumbs of an address lie in a field of the strip from `left`
/// and `w` wide: Which each is of `names`, its left edge and its width.
/// Where they do not all fit, it is the first that give way, as the start
/// of a path does, and the last is always among them.
pub fn crumbs<'a>(measure: &pango::Layout, names: impl Iterator<Item = &'a str>, left: f64, w: f64) -> Vec<(usize, f64, f64)> {
    let widths: Vec<f64> = names
        .map(|name| {
            measure.set_text(name);
            measure.pixel_size().0 as f64 + 2.0 * CRUMB_PAD
        })
        .collect();
    let Some(mut first) = widths.len().checked_sub(1) else {
        return Vec::new();
    };
    let room = w - 2.0 * CELL + CRUMB_PAD;
    let mut taken = widths[first];
    while first > 0 && taken + CRUMB_GAP + widths[first - 1] <= room {
        first -= 1;
        taken += CRUMB_GAP + widths[first];
    }
    let mut x = left + CELL - CRUMB_PAD;
    let mut crumbs = Vec::with_capacity(widths.len() - first);
    for (nth, w) in widths.into_iter().enumerate().skip(first) {
        let w = w.min(room);
        crumbs.push((nth, x, w));
        x += w + CRUMB_GAP;
    }
    crumbs
}

/// A crumb's name from `x` in `w`, the brightest where it is the last, and
/// a chevron after one that is not.
pub fn draw_crumb(cr: &cairo::Context, layout: &pango::Layout, theme: &Theme, name: &str, x: f64, w: f64, last: bool) {
    let mid = STRIP_H / 2.0;
    ink(cr, theme.fg, if last { 0.95 } else { 0.62 });
    show(cr, layout, name, x + CRUMB_PAD, mid, w - 2.0 * CRUMB_PAD, pango::EllipsizeMode::Middle, pango::Alignment::Left);
    if !last {
        ink(cr, theme.fg, 0.34);
        chevron(cr, x + w + CRUMB_GAP / 2.0, mid, 3.0, Toward::Right);
    }
}

/// The side's ground down the left of a window `height` high, `w` wide
/// under the strip, and the line at its right.
pub fn side(cr: &cairo::Context, theme: &Theme, w: f64, height: f64) {
    ink(cr, mix(theme.bg, theme.fg, 0.035), 1.0);
    cr.rectangle(0.0, STRIP_H, w, height - STRIP_H);
    let _ = cr.fill();
    line(cr, theme, w - 1.0, STRIP_H, 1.0, height - STRIP_H);
}

/// A label of the side, over the rows it names, its middle on `mid`.
pub fn side_label(cr: &cairo::Context, layout: &pango::Layout, theme: &Theme, w: f64, text: &str, mid: f64) {
    ink(cr, theme.fg, 0.5);
    show(cr, layout, text, BAR_INSET + CELL, mid, w - 2.0 * (BAR_INSET + CELL), pango::EllipsizeMode::End, pango::Alignment::Left);
}

/// How a row is marked, on the bar it lies on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A row of the side that is what the window shows.
    Shown,
    /// A chosen row: On the accent where its list has the keys, and on
    /// grey where it has not.
    Chosen { keyed: bool },
    /// The row the keys are on, where it is not chosen.
    Ringed,
    /// The row something dragged would be dropped on.
    Target,
}

/// A row's mark: Its bar from `x` and `w` wide, in the row at `y`.
pub fn mark(cr: &cairo::Context, theme: &Theme, mark: Mark, x: f64, y: f64, w: f64, row_h: f64) {
    torrentius::rounded_rect(cr, x, y + 1.0, w, row_h - 2.0, BAR_R);
    match mark {
        Mark::Shown => {
            ink(cr, theme.fg, 0.13);
            let _ = cr.fill();
        }
        Mark::Chosen { keyed } => {
            if keyed { ink(cr, theme.accent, 1.0) } else { ink(cr, theme.fg, 0.16) }
            let _ = cr.fill();
        }
        Mark::Ringed => {
            ink(cr, theme.accent, 0.8);
            cr.set_line_width(1.0);
            let _ = cr.stroke();
        }
        Mark::Target => {
            ink(cr, theme.accent, 0.22);
            let _ = cr.fill_preserve();
            ink(cr, theme.accent, 1.0);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }
    }
}

/// The ground of every second row of a list, which tells its rows apart.
pub fn stripe(cr: &cairo::Context, theme: &Theme, x: f64, y: f64, w: f64, row_h: f64) {
    ink(cr, theme.fg, 0.03);
    cr.rectangle(x, y, w, row_h);
    let _ = cr.fill();
}

/// The scroller's top and its length, for a list from `top` to `bottom`
/// down the window that shows `visible` of `len` rows from the `first`:
/// None where all of them are in sight.
pub fn scroller(top: f64, bottom: f64, visible: usize, len: usize, first: usize) -> Option<(f64, f64)> {
    let track = bottom - top - 2.0 * SCROLLER_END;
    let unseen = len.checked_sub(visible).filter(|&unseen| unseen > 0)?;
    let length = (track * visible as f64 / len as f64).max(SCROLLER_LEAST).min(track);
    Some((top + SCROLLER_END + (track - length) * first as f64 / unseen as f64, length))
}

/// The first row that list shows with the scroller's top `y` down the
/// window.
pub fn scrolled_to(top: f64, bottom: f64, visible: usize, len: usize, first: usize, y: f64) -> Option<usize> {
    let (_, length) = scroller(top, bottom, visible, len, first)?;
    let room = bottom - top - 2.0 * SCROLLER_END - length;
    let unseen = len.saturating_sub(visible);
    let along = if room > 0.0 { ((y - top - SCROLLER_END) / room).clamp(0.0, 1.0) } else { 0.0 };
    Some((along * unseen as f64).round() as usize)
}

/// The scroller drawn at the right of a window `width` wide.
pub fn draw_scroller(cr: &cairo::Context, theme: &Theme, width: f64, y: f64, length: f64) {
    torrentius::rounded_rect(cr, width - SCROLLER_W - 3.0, y, SCROLLER_W, length, SCROLLER_W / 2.0);
    ink(cr, theme.fg, 0.28);
    let _ = cr.fill();
}

/// The status bar's ground, from `x` and `w` wide, `h` high at `y`, and
/// the line over it.
pub fn status(cr: &cairo::Context, theme: &Theme, x: f64, y: f64, w: f64, h: f64) {
    ink(cr, mix(theme.bg, theme.fg, 0.035), 1.0);
    cr.rectangle(x, y, w, h);
    let _ = cr.fill();
    line(cr, theme, x, y, w, 1.0);
}

/// The sheet a question is asked on, hung from under the strip: Where it
/// is, and the left edge and the width of each of its answers.
pub struct Sheet {
    pub x: f64,
    pub w: f64,
    pub h: f64,
    pub answers: Vec<(f64, f64)>,
}

impl Sheet {
    /// The sheet of a window `width` wide whose answers are `words`, set
    /// from its right; a line of its text is `text_h` high.
    pub fn of(measure: &pango::Layout, width: f64, text_h: f64, words: &[&str]) -> Self {
        let w = SHEET_W.min(width - 2.0 * PAD);
        let x = ((width - w) / 2.0).round();
        let h = PAD + 2.0 * text_h + SHEET_LINES + PAD + ANSWER_H + PAD;
        let mut right = x + w - PAD;
        let mut set: Vec<(f64, f64)> = words
            .iter()
            .rev()
            .map(|word| {
                measure.set_text(word);
                let w = (measure.pixel_size().0 as f64 + 2.0 * ANSWER_PAD).max(ANSWER_LEAST);
                right -= w + ANSWER_GAP;
                (right + ANSWER_GAP, w)
            })
            .collect();
        set.reverse();
        Self { x, w, h, answers: set }
    }

    /// What of the sheet a point of the window is on: One of its answers,
    /// counted from the left, or the sheet beside them; none for a point
    /// off the sheet.
    pub fn at(&self, x: f64, y: f64) -> Option<Option<usize>> {
        if !(self.x..self.x + self.w).contains(&x) || !(STRIP_H..STRIP_H + self.h).contains(&y) {
            return None;
        }
        let top = STRIP_H + self.h - PAD - ANSWER_H;
        Some(self.answers.iter().position(|&(left, w)| (left..left + w).contains(&x)).filter(|_| (top..top + ANSWER_H).contains(&y)))
    }

    /// The sheet over a window `width` by `height` gone dim: What is
    /// asked, what an answer to it does, and its answers, the one chosen
    /// in the accent.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&self, cr: &cairo::Context, layout: &pango::Layout, theme: &Theme, (width, height): (f64, f64), text_h: f64, said: &str, more: &str, words: &[&str], chosen: usize) {
        let Theme { bg, fg, accent, .. } = *theme;
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.34);
        cr.rectangle(0.0, STRIP_H, width, height - STRIP_H);
        let _ = cr.fill();
        // Its foot's corners are round, and its head is the strip's edge.
        let _ = cr.save();
        cr.rectangle(self.x - 1.0, STRIP_H, self.w + 2.0, self.h + 1.0);
        cr.clip();
        torrentius::rounded_rect(cr, self.x, STRIP_H - SHEET_R, self.w, self.h + SHEET_R, SHEET_R);
        ink(cr, mix(bg, fg, 0.09), 1.0);
        let _ = cr.fill_preserve();
        cr.set_line_width(1.0);
        ink(cr, fg, 0.16);
        let _ = cr.stroke();
        let _ = cr.restore();

        let (x, room, line) = (self.x + PAD + 2.0, self.w - 2.0 * PAD - 4.0, STRIP_H + PAD + text_h / 2.0);
        let weight = pango::AttrList::new();
        weight.insert(pango::AttrInt::new_weight(pango::Weight::Semibold));
        layout.set_attributes(Some(&weight));
        ink(cr, fg, 0.96);
        show(cr, layout, said, x, line, room, pango::EllipsizeMode::End, pango::Alignment::Left);
        layout.set_attributes(None);
        ink(cr, fg, 0.66);
        show(cr, layout, more, x, line + text_h + SHEET_LINES, room, pango::EllipsizeMode::End, pango::Alignment::Left);

        let top = STRIP_H + self.h - PAD - ANSWER_H;
        for (n, (&(left, w), word)) in self.answers.iter().zip(words).enumerate() {
            torrentius::rounded_rect(cr, left, top, w, ANSWER_H, FIELD_R);
            if n == chosen { ink(cr, accent, 1.0) } else { ink(cr, mix(bg, fg, 0.2), 1.0) }
            let _ = cr.fill();
            if n == chosen { ink(cr, ON_BAR, 1.0) } else { ink(cr, fg, 0.92) }
            show(cr, layout, word, left, top + ANSWER_H / 2.0, w, pango::EllipsizeMode::End, pango::Alignment::Center);
        }
    }
}

/// Where the menu open hangs: From the bottom-left corner of a rectangle
/// of the window, to the right and down where it fits there; its panel's
/// size; and a count that is another whenever it shows something else,
/// for it to be drawn again by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hang {
    pub from: (i32, i32, i32, i32),
    pub size: (i32, i32),
    pub shown: u64,
}

/// A menu's rows as they are set down, what each that can be chosen does,
/// by its id, and the one the menu opens on.
pub struct Lines<P> {
    rows: Vec<menu::Row>,
    picks: Vec<P>,
    chosen: Option<usize>,
}

impl<P> Default for Lines<P> {
    fn default() -> Self {
        Self { rows: Vec::new(), picks: Vec::new(), chosen: None }
    }
}

impl<P> Lines<P> {
    /// A row, dim and never chosen where it does nothing.
    pub fn item(&mut self, label: &str, keys: Option<&str>, pick: Option<P>) {
        let disabled = pick.is_none();
        let id = pick.map_or(u64::MAX, |pick| {
            self.picks.push(pick);
            self.picks.len() as u64 - 1
        });
        self.rows.push(menu::Row::Item(Item { id, label: label.into(), keys: keys.map(Into::into), disabled, ..Default::default() }));
    }

    pub fn line(&mut self) {
        self.rows.push(menu::Row::Separator);
    }

    /// The menu opens with the row set down last chosen, as the one of a
    /// choice that holds is.
    pub fn choose(&mut self) {
        self.chosen = self.rows.len().checked_sub(1);
    }
}

// The menu open: What its rows do, and the rectangle of the window it
// hangs from.
struct Opened<P> {
    menu: Menu,
    picks: Vec<P>,
    from: (i32, i32, i32, i32),
}

/// The menus a window hangs, drawn as the bar's are: Their look, the one
/// open, and a count of what they have shown. The window keeps the menu
/// open and what each of its rows does, and takes every key while it is
/// open; its binary shows it on a surface of its own and hands the pointer
/// over it back.
pub struct Menus<P> {
    style: menu::Style,
    open: Option<Opened<P>>,
    shown: u64,
}

impl<P> Menus<P> {
    pub fn new(config: &Config) -> Result<Self, String> {
        Ok(Self { style: menu::Style::from_config(config)?, open: None, shown: 0 })
    }

    /// Another's look taken, as another config has it: A menu open, drawn
    /// as the config that was has it, is closed.
    pub fn restyle(&mut self, as_of: Self) {
        self.style = as_of.style;
        self.open = None;
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The menu open: Its rows, and the one chosen.
    pub fn menu(&self) -> Option<&Menu> {
        self.open.as_ref().map(|open| &open.menu)
    }

    /// Where the menu open hangs, and its size.
    pub fn hung(&self) -> Option<Hang> {
        self.open.as_ref().map(|open| Hang { from: open.from, size: (open.menu.w, open.menu.height()), shown: self.shown })
    }

    /// The menu open, drawn from the top-left of `cr` with its shadow round
    /// it: Its panel `menu::MARGIN` in from every edge.
    pub fn draw(&self, cr: &cairo::Context) -> Result<(), String> {
        let Some(open) = self.open.as_ref() else {
            return Ok(());
        };
        let drawn = open.menu.draw(&self.style)?;
        cr.set_source_surface(&drawn, 0.0, 0.0).map_err(|e| format!("the menu: {e}"))?;
        cr.paint().map_err(|e| format!("the menu: {e}"))
    }

    /// A menu of these rows hung from a rectangle of the window, the row it
    /// opens on chosen, or its first where a key opened it: Whether it was.
    pub fn hang(&mut self, from: (f64, f64, f64, f64), lines: Lines<P>, by_key: bool) -> bool {
        let Ok(mut menu) = Menu::new(&self.style, (0, 0), (0, u16::MAX as u32), lines.rows) else {
            return false;
        };
        if lines.chosen.is_some() {
            menu.selected = lines.chosen;
        } else if by_key {
            menu.step(true);
        }
        let (x, y, w, h) = from;
        let from = (x.floor() as i32, y.floor() as i32, w.round().max(1.0) as i32, h.round().max(1.0) as i32);
        self.shown += 1;
        self.open = Some(Opened { menu, picks: lines.picks, from });
        true
    }

    /// The pointer over the menu open, at a point of its panel: The row
    /// under it is chosen.
    pub fn over(&mut self, x: i32, y: i32) {
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let over = open.menu.item_at(x, y);
        if over.is_some() && over != open.menu.selected {
            open.menu.selected = over;
            self.shown += 1;
        }
    }

    /// A press on the menu open, at a point of its panel: On a row it picks
    /// it, elsewhere on the panel it does nothing, and off the panel it
    /// closes the menu.
    pub fn press(&mut self, x: i32, y: i32) -> Option<P> {
        let open = self.open.as_ref()?;
        match open.menu.item_at(x, y) {
            Some(index) => self.pick(index),
            None if open.menu.contains(x, y) => None,
            None => {
                self.open = None;
                None
            }
        }
    }

    /// A key while a menu is open, which takes them all: Up and Down choose
    /// among its rows, Return picks the one chosen and Escape closes it.
    pub fn key(&mut self, sym: u32) -> Option<P> {
        let open = self.open.as_mut()?;
        match sym {
            sym::UP | sym::DOWN => {
                let was = open.menu.selected;
                open.menu.step(sym == sym::DOWN);
                self.shown += (open.menu.selected != was) as u64;
                None
            }
            sym::RETURN | sym::KP_ENTER => {
                let index = open.menu.selected?;
                self.pick(index)
            }
            sym::ESCAPE => {
                self.open = None;
                None
            }
            _ => None,
        }
    }

    /// The menu open closed from outside it: Let go by the compositor, or
    /// by a press on the window.
    pub fn close(&mut self) {
        self.open = None;
    }

    // The row of the menu open at `index` picked: The menu closes, and what
    // the row stands for is handed back.
    fn pick(&mut self, index: usize) -> Option<P> {
        let open = self.open.take_if(|open| open.menu.item(index).is_some())?;
        let id = open.menu.item(index).map_or(usize::MAX, |item| item.id as usize);
        open.picks.into_iter().nth(id)
    }
}
