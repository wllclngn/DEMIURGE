// Bar: in-process compositor element. Each render frame, the
// compositor calls Bar::element() to obtain a TextureRenderElement sized
// to the monitor's width × bar height, drawn at the top of the screen above
// every window. core's painter draws it and says which regions it drew;
// those alone are uploaded.
//
// Why in-process: A layer-shell client would double the surface count
// and force a separate render pipeline. Doing it inside the compositor
// reuses the GlesRenderer that already handles client surfaces and lets
// the bar share state with the Wm directly (no IPC for active_tag
// changes, no protocol round-trips for redraw triggers).

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::ImportMem;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderBuffer, TextureRenderElement};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::utils::{Buffer, Logical, Point, Rectangle, Size, Transform};

use demiurge_core::bar::{Painter, Panel, View};
use demiurge_core::config::Config;
use demiurge_core::torrentius;

use crate::cycle::Tile;

pub struct Bar {
    painter: Painter,
    // Each monitor's bar and its texture, by monitor index.
    panels: Vec<Option<(Panel, TextureRenderBuffer<GlesTexture>)>>,
    // The open menu's pixels, and the version of the menu they show.
    menu: Option<(u64, TextureBuffer<GlesTexture>)>,
    // Each titled window's bar: Its title, focus and width as drawn, and
    // its pixels.
    titles: std::collections::HashMap<u64, (String, bool, u32, TextureBuffer<GlesTexture>)>,
    // The Alt+Tab overlay's panel: Its size, columns, tiles and choice as
    // drawn, and its pixels.
    cycle_panel: Option<((i32, i32), i32, Vec<Tile>, usize, TextureBuffer<GlesTexture>)>,
}

impl Bar {
    pub fn new(cfg: &Config) -> Result<Self, String> {
        Ok(Self {
            painter: Painter::new(cfg)?,
            panels: Vec::new(),
            menu: None,
            titles: std::collections::HashMap::new(),
            cycle_panel: None,
        })
    }

    pub fn height(&self) -> u32 {
        self.painter.height
    }

    /// The clock read again; true when it shows something new.
    pub fn tick_clock(&mut self) -> bool {
        self.painter.tick_clock()
    }

    /// Monitor `monitor`'s bar as a render element at `location`: Uploaded
    /// whole when it is new or its width changed, otherwise only in the
    /// regions the painter drew again.
    pub fn element(
        &mut self,
        renderer: &mut GlesRenderer,
        monitor: usize,
        location: (i32, i32),
        width: u32,
        view: &View,
    ) -> Result<TextureRenderElement<GlesTexture>, String> {
        let size = Size::<i32, Buffer>::from((width.max(1) as i32, self.painter.height.max(1) as i32));
        let opaque = Some(vec![Rectangle::<i32, Buffer>::from_size(size)]);
        if self.panels.len() <= monitor {
            self.panels.resize_with(monitor + 1, || None);
        }
        let painter = &self.painter;
        let shown = &mut self.panels[monitor];
        match shown {
            Some((panel, buffer)) if panel.width() == width => {
                let painted = painter.paint(panel, view);
                if !painted.is_empty() {
                    panel
                        .with_pixels(|pixels, _| {
                            painted.rects(panel).try_for_each(|r| {
                                let region = Rectangle::new((r.x, r.y).into(), (r.w, r.h).into());
                                buffer.update_from_memory(renderer, pixels, region, opaque.clone())
                            })
                        })?
                        .map_err(|e| format!("update_memory: {}", e))?;
                }
            }
            _ => {
                let mut panel = painter.panel(width)?;
                painter.paint(&mut panel, view);
                let buffer = panel
                    .with_pixels(|pixels, _| {
                        TextureRenderBuffer::from_memory(
                            renderer,
                            pixels,
                            Fourcc::Xrgb8888,
                            size,
                            false,
                            1,
                            Transform::Normal,
                            opaque,
                        )
                    })?
                    .map_err(|e| format!("import_memory: {}", e))?;
                *shown = Some((panel, buffer));
            }
        }
        let (_, buffer) = shown.as_ref().ok_or("bar panel missing")?;
        Ok(TextureRenderElement::from_texture_render_buffer(
            Point::from((location.0 as f64, location.1 as f64)),
            buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        ))
    }

    /// Window `id`'s title bar at `location`, `w` wide at `scale`, in the
    /// bar's font and colors; drawn again only when its title, focus or
    /// width changed.
    #[allow(clippy::too_many_arguments)]
    pub fn title_element(
        &mut self,
        renderer: &mut GlesRenderer,
        id: u64,
        location: (i32, i32),
        w: u32,
        title: &str,
        active: bool,
        scale: f64,
    ) -> Result<TextureRenderElement<GlesTexture>, String> {
        let drawn = self.titles.get(&id).is_some_and(|(t, a, tw, _)| t == title && *a == active && *tw == w);
        if !drawn {
            let h = demiurge_core::titlebar::HEIGHT as i32;
            let (mut surface, cr) = torrentius::new_surface(w.max(1) as i32, h)?;
            let style = &self.painter.style;
            let layout = style.layout(&cr);
            let colors = demiurge_core::titlebar::Colors { bg: style.bg, fg: style.fg };
            demiurge_core::titlebar::draw(&cr, &layout, w as f64, title, active, &colors);
            drop((layout, cr));
            surface.flush();
            let stride = surface.stride() as usize;
            let row_bytes = w.max(1) as usize * 4;
            let data = surface.data().map_err(|e| format!("title bar surface: {}", e))?;
            let mut pixels = Vec::with_capacity(row_bytes * h as usize);
            for row in 0..h as usize {
                pixels.extend_from_slice(&data[row * stride..row * stride + row_bytes]);
            }
            drop(data);
            let size = Size::<i32, Buffer>::from((w.max(1) as i32, h));
            let texture = renderer
                .import_memory(&pixels, Fourcc::Xrgb8888, size, false)
                .map_err(|e| format!("import_memory: {}", e))?;
            let opaque = Rectangle::<i32, Buffer>::from_size(size);
            let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, Some(vec![opaque]));
            self.titles.insert(id, (title.to_string(), active, w, buffer));
        }
        let buffer = &self.titles.get(&id).ok_or("title bar missing")?.3;
        let size = ((w as f64 * scale).round() as i32, (demiurge_core::titlebar::HEIGHT as f64 * scale).round() as i32);
        Ok(TextureRenderElement::from_texture_buffer(
            Point::from((location.0 as f64, location.1 as f64)),
            buffer,
            None,
            None,
            Some(size.into()),
            Kind::Unspecified,
        ))
    }

    /// The Alt+Tab overlay's panel at `location`, `size` big, its tiles in
    /// `cols` columns: An outline against each window's thumbnail, the
    /// accent's and two pixels on the chosen one, and each one's title under
    /// it, a minimized window's dim after the mark the tag menu gives it.
    pub fn cycle_element(
        &mut self,
        renderer: &mut GlesRenderer,
        location: (i32, i32),
        size: (i32, i32),
        cols: i32,
        tiles: &[Tile],
        chosen: usize,
    ) -> Result<TextureRenderElement<GlesTexture>, String> {
        use crate::cycle::{LABEL_H, PAD, TILE_H, TILE_W};
        let drawn = self
            .cycle_panel
            .as_ref()
            .is_some_and(|(s, c, t, ch, _)| *s == size && *c == cols && t.as_slice() == tiles && *ch == chosen);
        if !drawn {
            let (w, h) = size;
            let (mut surface, cr) = torrentius::new_surface(w, h)?;
            let style = &self.painter.style;
            let layout = style.layout(&cr);
            layout.set_width(TILE_W * pango::SCALE);
            layout.set_ellipsize(pango::EllipsizeMode::End);
            layout.set_alignment(pango::Alignment::Center);
            cr.set_source_rgb(style.bg.0, style.bg.1, style.bg.2);
            let _ = cr.paint();
            cr.set_source_rgb(style.tag_empty_fg.0, style.tag_empty_fg.1, style.tag_empty_fg.2);
            cr.set_line_width(1.0);
            cr.rectangle(0.5, 0.5, w as f64 - 1.0, h as f64 - 1.0);
            let _ = cr.stroke();
            for (i, tile) in tiles.iter().enumerate() {
                let i = i as i32;
                let (tx, ty) = (PAD + (i % cols) * (TILE_W + PAD), PAD + (i / cols) * (TILE_H + LABEL_H + PAD));
                // The line lies outside the thumbnail, whole pixels of it.
                let (ink, line) = if i as usize == chosen { (style.tag_focused_bg, 2.0) } else { (style.tag_empty_fg, 1.0) };
                let (x, y) = ((tx + (TILE_W - tile.size.0) / 2) as f64, (ty + (TILE_H - tile.size.1) / 2) as f64);
                cr.set_source_rgb(ink.0, ink.1, ink.2);
                cr.set_line_width(line);
                cr.rectangle(x - line / 2.0, y - line / 2.0, tile.size.0 as f64 + line, tile.size.1 as f64 + line);
                let _ = cr.stroke();
                let title = if tile.title.is_empty() { "(untitled)" } else { tile.title.as_str() };
                let ink = if tile.minimized { style.tag_empty_fg } else { style.fg };
                match tile.minimized {
                    true => layout.set_text(&format!("{} {}", demiurge_core::menu::MARK, title)),
                    false => layout.set_text(title),
                }
                cr.set_source_rgb(ink.0, ink.1, ink.2);
                cr.move_to(tx as f64, (ty + TILE_H + 6) as f64);
                pangocairo::functions::show_layout(&cr, &layout);
            }
            drop((layout, cr));
            surface.flush();
            let stride = surface.stride() as usize;
            let row_bytes = w as usize * 4;
            let data = surface.data().map_err(|e| format!("cycle panel surface: {}", e))?;
            let mut pixels = Vec::with_capacity(row_bytes * h as usize);
            for row in 0..h as usize {
                pixels.extend_from_slice(&data[row * stride..row * stride + row_bytes]);
            }
            drop(data);
            let buffer_size = Size::<i32, Buffer>::from((w, h));
            let texture = renderer
                .import_memory(&pixels, Fourcc::Xrgb8888, buffer_size, false)
                .map_err(|e| format!("import_memory: {}", e))?;
            let opaque = Rectangle::<i32, Buffer>::from_size(buffer_size);
            let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, Some(vec![opaque]));
            self.cycle_panel = Some((size, cols, tiles.to_vec(), chosen, buffer));
        }
        let buffer = &self.cycle_panel.as_ref().ok_or("cycle panel missing")?.4;
        Ok(TextureRenderElement::from_texture_buffer(
            Point::from((location.0 as f64, location.1 as f64)),
            buffer,
            None,
            None,
            None,
            Kind::Unspecified,
        ))
    }

    /// Forget the bars of windows no longer titled.
    pub fn keep_titles(&mut self, titled: impl Fn(u64) -> bool) {
        self.titles.retain(|&id, _| titled(id));
    }

    /// The open menu as a render element, its panel's corner at `panel`
    /// and its pixels uploaded again only when it changed: The panel with
    /// its shadow round it, blended over what is under them. The shadow is
    /// cut off where the bar the menu hangs from ends, so none of it falls
    /// on the bar.
    pub fn menu_element(
        &mut self,
        renderer: &mut GlesRenderer,
        panel: (i32, i32),
        open: &crate::menu::OpenMenu,
        style: &demiurge_core::menu::Style,
    ) -> Result<TextureRenderElement<GlesTexture>, String> {
        if self.menu.as_ref().map(|(v, _)| *v) != Some(open.version) {
            let mut surface = open.menu.draw(style)?;
            let size = Size::<i32, Buffer>::from((surface.width(), surface.height()));
            // Cairo's rows are the width's four bytes a pixel, with no pad.
            let pixels = surface.data().map_err(|e| format!("menu surface: {}", e))?;
            let texture = renderer
                .import_memory(&pixels, Fourcc::Argb8888, size, false)
                .map_err(|e| format!("import_memory: {}", e))?;
            drop(pixels);
            let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
            self.menu = Some((open.version, buffer));
        }
        let buffer = &self.menu.as_ref().ok_or("menu buffer missing")?.1;
        let margin = demiurge_core::menu::MARGIN;
        let cut = margin - crate::menu::DROP;
        let (w, h) = (open.menu.w + margin * 2, open.menu.height() + margin * 2);
        let shown = Rectangle::<f64, Logical>::new((0.0, cut as f64).into(), (w as f64, (h - cut) as f64).into());
        Ok(TextureRenderElement::from_texture_buffer(
            Point::from(((panel.0 - margin) as f64, (panel.1 - crate::menu::DROP) as f64)),
            buffer,
            None,
            Some(shown),
            None,
            Kind::Unspecified,
        ))
    }
}
