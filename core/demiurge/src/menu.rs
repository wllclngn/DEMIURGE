// The menus demiurge drops from its bar: A tag's windows, and Tux's menu.
// They are drawn as macOS drew its menus before it blurred them: An opaque
// panel with rounded corners, a hairline edge and a soft shadow under it,
// rows with room in them, a line between their groups, and the chosen row
// on a rounded bar of the accent. Here are a menu's rows, its size and
// place, its choice and its pixels; the compositor puts them on the screen
// and gives it the keys and the pointer.

use crate::config::Config;
use crate::torrentius;

// The panel's room above its first row and below its last, and between its
// sides and the bar the chosen row lies on.
const EDGE: i32 = 5;
// A row's text from the ends of that bar.
const PAD_X: i32 = 10;
// A row's height over its text's.
const ROW_PAD: i32 = 9;
const MIN_W: i32 = 220;
const MAX_W: i32 = 560;
const RADIUS: f64 = 9.0;
const CHOSEN_RADIUS: f64 = 5.0;
// A separator's room, its line through the middle.
const SEPARATOR_H: i32 = 11;
// The least room between a label and the keys at its row's end.
const KEYS_GAP: i32 = 28;
// The shadow: How far it reaches beyond the panel's shape, how far below
// the panel that shape lies, and how dark it is against the panel's edge.
const SHADOW_REACH: f64 = 24.0;
const SHADOW_DROP: f64 = 8.0;
const SHADOW_ALPHA: f64 = 0.42;
/// The room the shadow takes round the panel in the menu's pixels.
pub const MARGIN: i32 = (SHADOW_REACH + SHADOW_DROP) as i32;
/// The mark before a minimized window's name, as macOS marks one in its
/// Window menu.
pub const MARK: &str = "\u{25C6}";

/// A window's icon: Cairo ARGB32 pixels, premultiplied, width * 4 a row.
pub struct Icon {
    pub width: i32,
    pub height: i32,
    pub data: Vec<u8>,
}

pub enum Row {
    Item(Item),
    Separator,
    /// A month's calendar: Its name, its weekdays and six weeks of days.
    Month(Month),
}

const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];
// A month's rows in the panel: Its name, its weekdays, and the six weeks
// the longest month spread over the most weeks takes, so the panel keeps
// its height from month to month.
const MONTH_ROWS: i32 = 8;

/// A month of the calendar, `today` marked where it falls in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub year: i32,
    /// From 1.
    pub month: u32,
    pub today: Option<u32>,
    pub monday_first: bool,
}

impl Month {
    /// The month `today` (year, month, day) falls in.
    pub fn of(today: (i32, u32, u32), monday_first: bool) -> Self {
        Self { year: today.0, month: today.1, today: Some(today.2), monday_first }
    }

    /// The month `by` months on, back for a negative number, `today` marked
    /// if it falls in that one.
    pub fn stepped(self, by: i32, today: (i32, u32, u32)) -> Self {
        let months = self.year * 12 + self.month as i32 - 1 + by;
        let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
        Self { year, month, today: ((year, month) == (today.0, today.1)).then_some(today.2), ..self }
    }

    /// "December 2026".
    pub fn title(&self) -> String {
        format!("{} {}", MONTHS[(self.month.clamp(1, 12) - 1) as usize], self.year)
    }

    /// The weekdays' names in the order the weeks run.
    pub fn weekdays(&self) -> [&'static str; 7] {
        let mut names = WEEKDAYS;
        names.rotate_left(self.monday_first as usize);
        names
    }

    /// The six weeks' cells, a week after a week: Each a day of the month,
    /// or none before its first and after its last.
    pub fn days(&self) -> [Option<u32>; 42] {
        let first = crate::clock::weekday(self.year, self.month, 1);
        let lead = if self.monday_first { (first + 6) % 7 } else { first };
        let mut cells = [None; 42];
        for day in 1..=crate::clock::days_in(self.year, self.month) {
            cells[(lead + day - 1) as usize] = Some(day);
        }
        cells
    }
}

#[derive(Default)]
pub struct Item {
    pub id: u64,
    pub label: String,
    /// The diamond before the label and the label dim: A minimized window.
    pub marked: bool,
    /// Dim, and never chosen.
    pub disabled: bool,
    pub icon: Option<Icon>,
    /// The keys bound to what the row does, at its end.
    pub keys: Option<String>,
}

pub struct Style {
    font: pango::FontDescription,
    options: cairo::FontOptions,
    panel: (f64, f64, f64),
    ink: (f64, f64, f64),
    dim: (f64, f64, f64),
    accent: (f64, f64, f64),
    accent_ink: (f64, f64, f64),
}

impl Style {
    // The bar's font and colors, so a menu reads as part of the bar it
    // hangs from; its panel a shade lighter than the bar, which sets it off
    // from the bar and from a dark window under it.
    pub fn from_config(config: &Config) -> Result<Self, String> {
        let accent = if config.bar.tag_focused_bg.is_empty() {
            &config.appearance.accent
        } else {
            &config.bar.tag_focused_bg
        };
        let (r, g, b) = torrentius::parse_hex(&config.bar.bg);
        let lift = |c: f64| c + (1.0 - c) * 0.06;
        Ok(Self {
            font: pango::FontDescription::from_string(&config.bar.font),
            options: torrentius::make_font_options()?,
            panel: (lift(r), lift(g), lift(b)),
            ink: torrentius::parse_hex(&config.bar.fg),
            dim: torrentius::parse_hex(&config.bar.tag_empty_fg),
            accent: torrentius::parse_hex(accent),
            accent_ink: torrentius::parse_hex(&config.bar.tag_focused_fg),
        })
    }

    fn layout(&self, cr: &cairo::Context) -> pango::Layout {
        cr.set_font_options(&self.options);
        let layout = pangocairo::functions::create_layout(cr);
        layout.set_font_description(Some(&self.font));
        pangocairo::functions::context_set_font_options(&layout.context(), Some(&self.options));
        layout
    }
}

pub struct Menu {
    /// The panel's top-left corner on the screen, and its width.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    h: i32,
    rows: Vec<Row>,
    // Each row's top in the panel.
    tops: Vec<i32>,
    row_h: i32,
    // Where a row's mark, icon and label start, and an icon's side: The
    // mark and the icon take room only in a menu that has one.
    mark_x: i32,
    icon_x: i32,
    icon_side: i32,
    label_x: i32,
    // The room kept at a row's end for the widest keys.
    keys_room: i32,
    // A day's cell in a month, as wide as it is high at least.
    day_w: i32,
    /// The row chosen, by its place among the rows.
    pub selected: Option<usize>,
}

impl Menu {
    /// The menu with its panel's top-left corner at `at`, kept inside the
    /// monitor spanning `bounds` (x, width), as wide as its widest row
    /// needs; nothing chosen.
    pub fn new(style: &Style, at: (i32, i32), bounds: (i32, u32), rows: Vec<Row>) -> Result<Self, String> {
        let (probe, cr) = torrentius::new_surface(1, 1)?;
        let layout = style.layout(&cr);
        let width_of = |text: &str| {
            layout.set_text(text);
            layout.pixel_size().0
        };
        layout.set_text("Ag");
        let (_, text_h) = layout.pixel_size();
        let items = || rows.iter().filter_map(|row| if let Row::Item(item) = row { Some(item) } else { None });
        let widest = items().map(|i| width_of(&i.label)).max().unwrap_or(0);
        let keys_w = items().filter_map(|i| i.keys.as_deref()).map(width_of).max().unwrap_or(0);
        let mark_w = if items().any(|i| i.marked) { width_of(MARK) + PAD_X / 2 } else { 0 };
        let icon_side = if items().any(|i| i.icon.is_some()) { text_h } else { 0 };
        let day_w = (width_of("00").max(width_of("We")) + PAD_X).max(text_h + ROW_PAD);
        let month_w = if rows.iter().any(|row| matches!(row, Row::Month(_))) { day_w * 7 + (EDGE + PAD_X) * 2 } else { 0 };
        drop((layout, cr, probe));

        let mark_x = EDGE + PAD_X;
        let icon_x = mark_x + mark_w;
        let label_x = if icon_side > 0 { icon_x + icon_side + PAD_X / 2 + 2 } else { icon_x };
        let keys_room = if keys_w > 0 { KEYS_GAP + keys_w } else { 0 };
        let w = (label_x + widest + keys_room + PAD_X + EDGE).max(month_w).clamp(MIN_W, MAX_W);
        let row_h = text_h + ROW_PAD;
        let mut y = EDGE;
        let tops = rows
            .iter()
            .map(|row| {
                let top = y;
                y += match row {
                    Row::Item(_) => row_h,
                    Row::Separator => SEPARATOR_H,
                    Row::Month(_) => row_h * MONTH_ROWS,
                };
                top
            })
            .collect();
        let x = at.0.min(bounds.0 + bounds.1 as i32 - w).max(bounds.0);
        Ok(Self { x, y: at.1, w, h: y + EDGE, rows, tops, row_h, mark_x, icon_x, icon_side, label_x, keys_room, day_w, selected: None })
    }

    pub fn height(&self) -> i32 {
        self.h
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The row at `index`, if it is one to choose.
    pub fn item(&self, index: usize) -> Option<&Item> {
        match self.rows.get(index) {
            Some(Row::Item(item)) if !item.disabled => Some(item),
            _ => None,
        }
    }

    /// Whether a point in the screen's coordinates is on the panel.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The row to choose under a point in the screen's coordinates.
    pub fn item_at(&self, x: i32, y: i32) -> Option<usize> {
        if !self.contains(x, y) {
            return None;
        }
        let y = y - self.y;
        (0..self.rows.len()).find(|&i| self.item(i).is_some() && y >= self.tops[i] && y < self.tops[i] + self.row_h)
    }

    /// Where day cell `cell` (a week after a week, from 0) of the month
    /// that is row `row` lies on the screen: (x, y, width, height).
    pub fn day_cell(&self, row: usize, cell: usize) -> Option<(i32, i32, i32, i32)> {
        let Some(Row::Month(_)) = self.rows.get(row) else {
            return None;
        };
        let (col, week) = ((cell % 7) as i32, (cell / 7) as i32);
        let left = (self.w - self.day_w * 7) / 2;
        Some((self.x + left + col * self.day_w, self.y + self.tops[row] + (2 + week) * self.row_h, self.day_w, self.row_h))
    }

    // A month: Its name centered over its weekdays, the days under them in
    // six weeks, each centered in its cell, and today on a rounded square of
    // the accent, as the bar's tag in view lies on one.
    fn draw_month(&self, cr: &cairo::Context, layout: &pango::Layout, style: &Style, month: &Month, top: f64) {
        let (cell_w, cell_h) = (self.day_w as f64, self.row_h as f64);
        let left = ((self.w - self.day_w * 7) / 2) as f64;
        let centered = |text: &str, x: f64, y: f64, width: f64, ink: (f64, f64, f64)| {
            layout.set_text(text);
            let (tw, th) = layout.pixel_size();
            cr.set_source_rgb(ink.0, ink.1, ink.2);
            cr.move_to(x + ((width - tw as f64) / 2.0).round(), y + ((cell_h - th as f64) / 2.0).round());
            pangocairo::functions::show_layout(cr, layout);
        };
        centered(&month.title(), left, top, cell_w * 7.0, style.ink);
        for (col, name) in month.weekdays().into_iter().enumerate() {
            centered(name, left + col as f64 * cell_w, top + cell_h, cell_w, style.dim);
        }
        for (cell, day) in month.days().into_iter().enumerate() {
            let Some(day) = day else {
                continue;
            };
            let (x, y) = (left + (cell % 7) as f64 * cell_w, top + (2 + cell / 7) as f64 * cell_h);
            let today = month.today == Some(day);
            if today {
                torrentius::rounded_rect(cr, x + 2.0, y + 2.0, cell_w - 4.0, cell_h - 4.0, CHOSEN_RADIUS);
                cr.set_source_rgb(style.accent.0, style.accent.1, style.accent.2);
                let _ = cr.fill();
            }
            centered(&day.to_string(), x, y, cell_w, if today { style.accent_ink } else { style.ink });
        }
    }

    /// Move the choice to the next row to choose, wrapping; the first step
    /// from no choice lands on the first such row, or the last.
    pub fn step(&mut self, forward: bool) {
        let n = self.rows.len();
        let from = match (self.selected, forward) {
            (Some(i), _) => i,
            (None, true) => n.saturating_sub(1),
            (None, false) => 0,
        };
        let next = (1..=n).map(|k| if forward { (from + k) % n } else { (from + n - k) % n }).find(|&i| self.item(i).is_some());
        if next.is_some() {
            self.selected = next;
        }
    }

    /// The menu's pixels with its shadow round them: Cairo ARGB32,
    /// premultiplied, the panel MARGIN in from every edge.
    pub fn draw(&self, style: &Style) -> Result<cairo::ImageSurface, String> {
        let (full_w, full_h) = (self.w + MARGIN * 2, self.h + MARGIN * 2);
        let stride = full_w * 4;
        let mut pixels = vec![0u8; (stride * full_h) as usize];
        shadow(&mut pixels, full_w, full_h, self.w as f64, self.h as f64);
        let surface = cairo::ImageSurface::create_for_data(pixels, cairo::Format::ARgb32, full_w, full_h, stride)
            .map_err(|e| format!("menu surface {}x{}: {}", full_w, full_h, e))?;
        let cr = cairo::Context::new(&surface).map_err(|e| format!("cairo context: {}", e))?;
        cr.translate(MARGIN as f64, MARGIN as f64);
        let (w, h) = (self.w as f64, self.h as f64);

        // A dark hairline round the panel, the panel, and a light one just
        // inside its edge.
        cr.set_line_width(1.0);
        torrentius::rounded_rect(&cr, -0.5, -0.5, w + 1.0, h + 1.0, RADIUS + 0.5);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.55);
        let _ = cr.stroke();
        torrentius::rounded_rect(&cr, 0.0, 0.0, w, h, RADIUS);
        cr.set_source_rgb(style.panel.0, style.panel.1, style.panel.2);
        let _ = cr.fill();
        torrentius::rounded_rect(&cr, 0.5, 0.5, w - 1.0, h - 1.0, RADIUS - 0.5);
        cr.set_source_rgba(1.0, 1.0, 1.0, 0.09);
        let _ = cr.stroke();

        let label = style.layout(&cr);
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_width((self.w - self.label_x - self.keys_room - PAD_X - EDGE) * pango::SCALE);
        let plain = style.layout(&cr);
        for (i, (row, &top)) in self.rows.iter().zip(&self.tops).enumerate() {
            let top = top as f64;
            let item = match row {
                Row::Item(item) => item,
                Row::Separator => {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.10);
                    cr.rectangle((EDGE + PAD_X) as f64, top + (SEPARATOR_H / 2) as f64, w - ((EDGE + PAD_X) * 2) as f64, 1.0);
                    let _ = cr.fill();
                    continue;
                }
                Row::Month(month) => {
                    self.draw_month(&cr, &plain, style, month, top);
                    continue;
                }
            };
            let chosen = self.selected == Some(i);
            if chosen {
                torrentius::rounded_rect(&cr, EDGE as f64, top, w - (EDGE * 2) as f64, self.row_h as f64, CHOSEN_RADIUS);
                cr.set_source_rgb(style.accent.0, style.accent.1, style.accent.2);
                let _ = cr.fill();
            }
            let (ink, faint) = match (chosen, item.disabled || item.marked) {
                (true, _) => (style.accent_ink, style.accent_ink),
                (false, true) => (style.dim, style.dim),
                (false, false) => (style.ink, style.dim),
            };
            cr.set_source_rgb(ink.0, ink.1, ink.2);
            label.set_text(&item.label);
            let (_, text_h) = label.pixel_size();
            let text_y = top + ((self.row_h - text_h) / 2) as f64;
            cr.move_to(self.label_x as f64, text_y);
            pangocairo::functions::show_layout(&cr, &label);
            if item.marked {
                plain.set_text(MARK);
                cr.move_to(self.mark_x as f64, text_y);
                pangocairo::functions::show_layout(&cr, &plain);
            }
            if let Some(keys) = &item.keys {
                plain.set_text(keys);
                cr.set_source_rgb(faint.0, faint.1, faint.2);
                cr.move_to((self.w - EDGE - PAD_X - plain.pixel_size().0) as f64, text_y);
                pangocairo::functions::show_layout(&cr, &plain);
            }
            if let Some(icon) = &item.icon {
                let top = top + ((self.row_h - self.icon_side) / 2) as f64;
                draw_icon(&cr, icon, self.icon_x as f64, top, self.icon_side as f64);
            }
        }
        drop((label, plain, cr));
        surface.flush();
        Ok(surface)
    }
}

// The shadow under a panel `panel_w` by `panel_h`, into the alpha of
// premultiplied black: The panel's own shape lying SHADOW_DROP lower,
// fading out over SHADOW_REACH from its edge.
fn shadow(pixels: &mut [u8], w: i32, h: i32, panel_w: f64, panel_h: f64) {
    let (half_w, half_h) = (panel_w / 2.0, panel_h / 2.0);
    let (cx, cy) = (MARGIN as f64 + half_w, MARGIN as f64 + SHADOW_DROP + half_h);
    for y in 0..h {
        for x in 0..w {
            // How far outside the rounded shape the pixel's middle is.
            let qx = (x as f64 + 0.5 - cx).abs() - (half_w - RADIUS);
            let qy = (y as f64 + 0.5 - cy).abs() - (half_h - RADIUS);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - RADIUS;
            let near = (1.0 - outside / SHADOW_REACH).clamp(0.0, 1.0);
            pixels[((y * w + x) * 4 + 3) as usize] = (SHADOW_ALPHA * near * near * 255.0).round() as u8;
        }
    }
}

// `icon` scaled into the square of side `side` at (x, y).
pub(crate) fn draw_icon(cr: &cairo::Context, icon: &Icon, x: f64, y: f64, side: f64) {
    let Ok(pixels) =
        cairo::ImageSurface::create_for_data(icon.data.clone(), cairo::Format::ARgb32, icon.width, icon.height, icon.width * 4)
    else {
        return;
    };
    cr.save().ok();
    cr.translate(x, y);
    cr.scale(side / icon.width as f64, side / icon.height as f64);
    let _ = cr.set_source_surface(&pixels, 0.0, 0.0);
    let _ = cr.paint();
    cr.restore().ok();
}
