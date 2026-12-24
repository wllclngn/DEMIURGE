// Alt+Tab under demiurge: The cycle walks the windows most
// recently used first, focusing each as it goes while the ring stays as it
// was, and the window chosen goes to the ring's front once Alt, or Super for
// the cycle across tags, is let go. A minimized window is walked too and
// stays hidden while the cycle lasts: It comes back if the cycle ends on
// it. With `[general] alt_tab_preview` on, an
// overlay on the focused monitor shows the candidates while the cycle lasts:
// Each window's surfaces rendered small into a texture of its own, as the
// window's own elements would collide with it in the scene, its title under
// it, an outline against it that is the accent's on the chosen one, a
// minimized one dim and marked as the tag menu marks it.

use demiurge_core::mru::CycleState;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Kind;
use smithay::backend::renderer::element::surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree};
use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::utils::draw_render_elements;
use smithay::backend::renderer::{Bind, Color32F, Frame, Offscreen, Renderer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Logical, Physical, Point, Rectangle, Size, Transform};

use crate::bar::Bar;
use crate::render::DemiurgeElement;
use crate::wm::Wm;

// A tile's room for a thumbnail, the title under it and the space around.
pub const TILE_W: i32 = 240;
pub const TILE_H: i32 = 150;
pub const LABEL_H: i32 = 26;
pub const PAD: i32 = 16;
// How much of itself a minimized window's thumbnail shows, over black.
const DIM: f32 = 0.4;

/// A window of the cycle as the overlay's panel draws it.
#[derive(Clone, PartialEq)]
pub struct Tile {
    pub title: String,
    pub minimized: bool,
    /// Its thumbnail's size, which lies in the middle of its tile.
    pub size: (i32, i32),
}

impl Wm {
    /// A cycle bind pressed: The first press starts the cycle at the window
    /// after the focused one (or the one before it, backward), each later
    /// one steps; the target is focused, its tag shown if no monitor shows
    /// it. With the focus on none of them it starts at the ring's front, so
    /// a tag's only window, minimized, is one press away.
    pub fn mru_cycle(&mut self, forward: bool, global: bool) {
        let (candidates, index) = match self.cycle.take() {
            Some(mut cycle) => {
                if cycle.candidates.len() < 2 {
                    self.cycle = Some(cycle);
                    return;
                }
                cycle.advance(forward);
                (cycle.candidates, cycle.index)
            }
            None => {
                let tag = self.active_tags[self.focused_monitor];
                let candidates: Vec<u64> = self
                    .mru
                    .as_slice()
                    .iter()
                    .copied()
                    .filter(|&id| self.clients.iter().any(|c| c.id == id && (global || c.tag == tag)))
                    .collect();
                let len = candidates.len();
                let index = match (candidates.iter().position(|&id| self.focused == Some(id)), forward) {
                    // The focused window alone is no cycle.
                    (Some(_), _) if len < 2 => return,
                    (Some(at), true) => (at + 1) % len,
                    (Some(at), false) => (at + len - 1) % len,
                    (None, _) if len == 0 => return,
                    (None, true) => 0,
                    (None, false) => len - 1,
                };
                (candidates, index)
            }
        };
        let target = candidates[index];
        self.cycle = Some(CycleState { candidates, index });
        self.walk_to(target);
        self.queue_redraw();
    }

    // The cycle on `target`: Its tag shown if no monitor shows it, and the
    // window focused unless it is minimized, which it stays while the cycle
    // lasts.
    fn walk_to(&mut self, target: u64) {
        let Some((tag, minimized)) = self.clients.iter().find(|c| c.id == target).map(|c| (c.tag, c.minimized)) else {
            return;
        };
        if !self.active_tags.contains(&tag) {
            self.view_tag(tag);
        }
        if !minimized {
            self.focus_client(target);
        }
    }

    /// Window `id` is gone: A cycle goes on over the rest, on the window
    /// after it where it was the one chosen, and ends where fewer than two
    /// are left to walk.
    pub(crate) fn drop_from_cycle(&mut self, id: u64) {
        let Some(cycle) = self.cycle.as_mut() else {
            return;
        };
        let Some(at) = cycle.candidates.iter().position(|&candidate| candidate == id) else {
            return;
        };
        cycle.candidates.remove(at);
        if at < cycle.index {
            cycle.index -= 1;
        }
        cycle.index = cycle.index.checked_rem(cycle.candidates.len()).unwrap_or(0);
        if cycle.candidates.len() < 2 {
            self.finish_cycle();
        }
        let target = self.cycle.as_ref().and_then(|cycle| cycle.current());
        if let Some(target) = target {
            self.walk_to(target);
        }
        self.queue_redraw();
    }

    /// The cycle's modifier let go: The window chosen goes to the ring's
    /// front, back on its tag and focused if it was minimized.
    pub(crate) fn finish_cycle(&mut self) {
        if let Some(cycle) = self.cycle.take() {
            if let Some(target) = cycle.current() {
                if self.clients.iter().any(|c| c.id == target && c.minimized) {
                    self.restore(target);
                    self.focus_client(target);
                }
                self.mru.on_focus(target);
            }
            self.queue_redraw();
        }
    }
}

/// The overlay for `cycle` on the monitor at `origin` of `monitor`'s size:
/// The thumbnails, then the panel behind them, front to back.
pub(crate) fn overlay(
    renderer: &mut GlesRenderer,
    wm: &Wm,
    bar: &mut Bar,
    cycle: &CycleState<u64>,
    monitor: (i32, i32, u32, u32),
    origin: Point<i32, Logical>,
) -> Result<Vec<DemiurgeElement>, String> {
    let (mx, my, mw, mh) = monitor;
    let n = cycle.candidates.len() as i32;
    let cols = n.min(((mw as i32 - PAD) / (TILE_W + PAD)).max(1));
    let rows = (n + cols - 1) / cols;
    let (pw, ph) = (cols * (TILE_W + PAD) + PAD, rows * (TILE_H + LABEL_H + PAD) + PAD);
    let (px, py) = (mx + (mw as i32 - pw) / 2, my + (mh as i32 - ph) / 2);
    let tile = |i: i32| (px + PAD + (i % cols) * (TILE_W + PAD), py + PAD + (i / cols) * (TILE_H + LABEL_H + PAD));

    let mut out = Vec::new();
    let mut tiles = Vec::new();
    for (i, &id) in cycle.candidates.iter().enumerate() {
        let Some(c) = wm.clients.iter().find(|c| c.id == id) else {
            tiles.push(Tile { title: String::new(), minimized: false, size: (TILE_W, TILE_H) });
            continue;
        };
        let (cw, ch) = (c.w.max(1) as f64, c.h.saturating_sub(c.decor).max(1) as f64);
        let scale = (TILE_W as f64 / cw).min(TILE_H as f64 / ch).min(1.0);
        let size = ((cw * scale).round().max(1.0) as i32, (ch * scale).round().max(1.0) as i32);
        tiles.push(Tile { title: c.toplevel.title(), minimized: c.minimized, size });
        let Some(surface) = c.toplevel.wl_surface() else {
            continue;
        };
        let (tx, ty) = tile(i as i32);
        // The surface's own origin, past its window geometry's offset.
        let inset = c.surface_origin() - Point::from((c.x, c.y + c.decor as i32));
        let at = (tx + (TILE_W - size.0) / 2 - origin.x, ty + (TILE_H - size.1) / 2 - origin.y);
        let alpha = if c.minimized { DIM } else { 1.0 };
        out.push(DemiurgeElement::Texture(thumbnail(renderer, &surface, inset, scale, size, at, alpha)?));
    }
    let panel = bar.cycle_element(renderer, (px - origin.x, py - origin.y), (pw, ph), cols, &tiles, cycle.index)?;
    out.push(DemiurgeElement::Texture(panel));
    Ok(out)
}

// `surface` and its subsurfaces at `scale`, `inset` from its window's corner,
// rendered into a texture `size` big, `alpha` of themselves over black,
// shown at `at`.
fn thumbnail(
    renderer: &mut GlesRenderer,
    surface: &WlSurface,
    inset: Point<i32, Logical>,
    scale: f64,
    size: (i32, i32),
    at: (i32, i32),
    alpha: f32,
) -> Result<TextureRenderElement<GlesTexture>, String> {
    let from = Point::<i32, Physical>::from(((inset.x as f64 * scale).round() as i32, (inset.y as f64 * scale).round() as i32));
    let elements: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
        render_elements_from_surface_tree(renderer, surface, from, scale, alpha, Kind::Unspecified);
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, Size::<i32, Buffer>::from(size))
        .map_err(|e| format!("thumbnail buffer: {}", e))?;
    {
        let physical = Size::<i32, Physical>::from(size);
        let damage = [Rectangle::from_size(physical)];
        let mut framebuffer = renderer.bind(&mut texture).map_err(|e| format!("bind thumbnail: {}", e))?;
        let mut frame = renderer
            .render(&mut framebuffer, physical, Transform::Normal)
            .map_err(|e| format!("render thumbnail: {}", e))?;
        frame.clear(Color32F::new(0.0, 0.0, 0.0, 1.0), &damage).map_err(|e| format!("clear thumbnail: {}", e))?;
        draw_render_elements(&mut frame, 1.0, &elements, &damage).map_err(|e| format!("draw thumbnail: {}", e))?;
        let _ = frame.finish().map_err(|e| format!("finish thumbnail: {}", e))?;
    }
    let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
    Ok(TextureRenderElement::from_texture_buffer(
        Point::from((at.0 as f64, at.1 as f64)),
        &buffer,
        None,
        None,
        None,
        Kind::Unspecified,
    ))
}
