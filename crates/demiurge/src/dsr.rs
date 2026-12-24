// Dynamic Super Resolution, in the compositor, which owns the whole of the
// way to the screen. Each monitor takes the multiplier and the filter of the
// `[[display]]` entry that matches it, and has a pass of its own. When a
// monitor's multiplier is above 1.0, each of its frames:
//
//   1. The windows are drawn at multiplier times their size into an
//      offscreen GLES texture of native size * multiplier, reallocated
//      when the output's size or its multiplier changes.
//   2. That texture is downscaled to the output's native size through a
//      Lanczos-3 filter (lanczos.frag), separable, an axis a pass: Drawn
//      into a second texture at the native width, then onto the output at
//      the native height. An entry with `filter = "nearest"` has each of
//      the panel's pixels take one rendered pixel instead (nearest.frag).
//      A GPU that refuses the shader gets GL_LINEAR's bilinear downscale.
//
// The bar is not part of the pass; it stays crisp at native size. What the
// pass drew is counted as shown on its output, as what is drawn straight
// onto the output is: A window is asked for its frames, and told when they
// were shown, by the output that shows it.
//
// At a multiplier of 1.0 none of this runs, and a GPU that cannot hold the
// offscreen texture draws the monitor without the pass.
//
// Every surface is told to render at the multiplier of the monitor showing
// it: wl_surface's preferred buffer scale, the multiplier rounded up, and
// wp-fractional-scale-v1's preferred scale, the multiplier itself. A client
// that listens hands in a buffer the pass draws a texel to a pixel, which
// is what the downscale supersamples.

use demiurge_core::config::Display;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::texture::{TextureBuffer, TextureRenderElement};
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElementPresentationState, RenderElementState, RenderElementStates};
use smithay::backend::renderer::gles::element::TextureShaderElement;
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType};
use smithay::backend::renderer::utils::draw_render_elements;
use smithay::backend::renderer::{Bind, Color32F, Frame, Offscreen, Renderer, Texture};
use smithay::desktop::{PopupKind, find_popup_root_surface};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::{SurfaceData, send_surface_state, with_states, with_surface_tree_downward, TraversalAction};
use smithay::wayland::fractional_scale::{FractionalScaleHandler, with_fractional_scale};

use crate::render::DemiurgeElement;
use crate::wm::Wm;

const LANCZOS: &str = include_str!("lanczos.frag");
const NEAREST: &str = include_str!("nearest.frag");

// Lanczos-3's taps reach four times the panel's size and no further
// (lanczos.frag), and a client told to render at more would hand in buffers
// larger than a GPU holds.
const MAX_MULTIPLIER: f64 = 4.0;

/// What `[[display]]` asks of one monitor's pass.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    /// 1.0 = off, 2.0 = render at 2x and downscale, etc.
    pub multiplier: f64,
    /// Each of the panel's pixels takes one rendered pixel, where the pass
    /// otherwise filters them through Lanczos-3.
    pub nearest: bool,
}

impl Default for Sampling {
    fn default() -> Self {
        Self { multiplier: 1.0, nearest: false }
    }
}

impl Sampling {
    /// The pass of the monitor `entry` matches; none for a monitor no
    /// entry matches. A multiplier below 1.0 is taken as 1.0, and one past
    /// what the pass filters is held to it.
    pub fn of(entry: Option<&Display>) -> Self {
        let Some(entry) = entry else {
            return Self::default();
        };
        let asked = entry.dsr_multiplier;
        let multiplier = if asked.is_finite() { asked.clamp(1.0, MAX_MULTIPLIER) } else { 1.0 };
        if asked > MAX_MULTIPLIER || !asked.is_finite() {
            tracing::warn!("[dsr] dsr_multiplier {} for '{}' is beyond the pass, {} instead", asked, entry.r#match, multiplier);
        }
        Self { multiplier, nearest: entry.nearest() }
    }

    /// True iff the DSR pass is active (multiplier > 1.0).
    pub fn active(&self) -> bool {
        self.multiplier > 1.0
    }

    /// The scale a surface on this monitor renders at.
    pub fn scale(&self) -> f64 {
        self.multiplier.max(1.0)
    }
}

/// One output's pass: Its targets, kept from frame to frame.
#[derive(Default)]
pub struct Dsr {
    /// Offscreen render target, allocated on the first frame that
    /// needs it and reallocated when the size to render at changes.
    offscreen: Option<GlesTexture>,
    /// The (high-res) size the offscreen was allocated at.
    last_render_size: Option<(i32, i32)>,
    /// The scene narrowed to the output's width, and its size.
    narrowed: Option<GlesTexture>,
    narrowed_size: Option<(i32, i32)>,
    /// The Lanczos program and the nearest one, each compiled on the first
    /// frame that needs it; None inside once the GPU has refused it.
    lanczos: Option<Option<GlesTexProgram>>,
    nearest: Option<Option<GlesTexProgram>>,
    /// The size the GPU refused an offscreen target at, not asked for again.
    refused: Option<(i32, i32)>,
    /// What the frame's pass drew of the scene, and how much of the output
    /// each took, in its own pixels.
    shown: Vec<(Id, usize)>,
}

/// The high-resolution render size from the native scanout size, to the
/// nearest pixel.
pub fn render_size(native: Size<i32, Physical>, multiplier: f64) -> (i32, i32) {
    let w = (native.w as f64 * multiplier).round() as i32;
    let h = (native.h as f64 * multiplier).round() as i32;
    (w.max(1), h.max(1))
}

impl Dsr {
    /// Whether the pass can run at `multiplier`: Its offscreen target is
    /// there, or the GPU makes it. One the GPU refuses is asked for once.
    pub fn ready(&mut self, renderer: &mut GlesRenderer, native: Size<i32, Physical>, multiplier: f64) -> bool {
        let (rw, rh) = render_size(native, multiplier);
        if self.refused == Some((rw, rh)) {
            return false;
        }
        match self.ensure_offscreen(renderer, rw, rh, multiplier) {
            Ok(_) => true,
            Err(e) => {
                tracing::warn!("[dsr] no pass at multiplier {}, the monitor is drawn without it: {}", multiplier, e);
                self.refused = Some((rw, rh));
                self.release();
                false
            }
        }
    }

    /// The targets given back: The monitor is drawn without the pass.
    pub fn release(&mut self) {
        self.offscreen = None;
        self.last_render_size = None;
        self.narrowed = None;
        self.narrowed_size = None;
        self.shown.clear();
    }

    /// A frame begins, and the pass has drawn nothing of it yet: It draws
    /// nothing of one that shows no window, under the lock or blanked.
    pub fn begin(&mut self) {
        self.shown.clear();
    }

    /// What the pass drew, added to what the frame drew straight onto the
    /// output: The output's damage tracker sees the pass as one texture,
    /// and knows nothing of the windows in it.
    pub fn record(&self, states: &mut RenderElementStates) {
        let presentation_state = RenderElementPresentationState::Rendering { reason: None };
        for (id, visible_area) in &self.shown {
            let state = RenderElementState { visible_area: *visible_area, presentation_state, needs_capture: false };
            states.states.insert(id.clone(), state);
        }
    }

    // Draw `scene`, built at the multiplier's scale, into the offscreen
    // target and return it as one element at the output's native size.
    pub fn downscale(
        &mut self,
        renderer: &mut GlesRenderer,
        native: Size<i32, Physical>,
        sampling: Sampling,
        scene: &[DemiurgeElement],
    ) -> Result<DemiurgeElement, String> {
        let (rw, rh) = render_size(native, sampling.multiplier);
        let full = self.draw_scene(renderer, rw, rh, sampling.multiplier, scene)?;
        // What of the scene lies on this output, a window on another
        // monitor left out.
        let (target, scale) = (Rectangle::from_size((rw, rh).into()), Scale::from(sampling.multiplier));
        let per_pixel = sampling.multiplier * sampling.multiplier;
        self.shown.clear();
        self.shown.extend(scene.iter().filter_map(|element| {
            let seen = element.geometry(scale).intersection(target)?;
            let area = (seen.size.w as f64 * seen.size.h as f64 / per_pixel) as usize;
            (area > 0).then(|| (element.id().clone(), area))
        }));
        if sampling.nearest {
            let names = [UniformName::new("size", UniformType::_2f)];
            let program = compiled(&mut self.nearest, renderer, NEAREST, &names, "nearest");
            let whole = at_native(renderer, full, native);
            return Ok(match program {
                Some(program) => {
                    DemiurgeElement::Shaded(TextureShaderElement::new(whole, program, vec![Uniform::new("size", (rw as f32, rh as f32))]))
                }
                None => DemiurgeElement::Texture(whole),
            });
        }
        let names = [
            UniformName::new("size", UniformType::_2f),
            UniformName::new("axis", UniformType::_2f),
            UniformName::new("ratio", UniformType::_1f),
        ];
        let Some(program) = compiled(&mut self.lanczos, renderer, LANCZOS, &names, "Lanczos") else {
            return Ok(DemiurgeElement::Texture(at_native(renderer, full, native)));
        };
        // Narrowed: The scene filtered along its width onto the native width.
        let mut narrowed = self.ensure_narrowed(renderer, native.w, rh)?.clone();
        {
            let size = Size::<i32, Physical>::from((native.w, rh));
            let whole = Rectangle::from_size(size);
            let mut framebuffer = renderer.bind(&mut narrowed).map_err(|e| format!("bind narrowed: {}", e))?;
            let mut frame = renderer
                .render(&mut framebuffer, size, Transform::Normal)
                .map_err(|e| format!("render narrowed: {}", e))?;
            frame
                .render_texture_from_to(
                    &full,
                    Rectangle::from_size((rw as f64, rh as f64).into()),
                    whole,
                    &[whole],
                    &[whole],
                    Transform::Normal,
                    1.0,
                    Some(&program),
                    &uniforms((rw, rh), (1.0, 0.0), rw as f32 / native.w as f32),
                )
                .map_err(|e| format!("narrow: {}", e))?;
            let _ = frame.finish().map_err(|e| format!("finish narrowed: {}", e))?;
        }
        // Then along its height, as it is drawn onto the output.
        let ratio = rh as f32 / native.h as f32;
        Ok(DemiurgeElement::Shaded(TextureShaderElement::new(
            at_native(renderer, narrowed, native),
            program,
            uniforms((native.w, rh), (0.0, 1.0), ratio),
        )))
    }

    // The scene at the multiplier's scale, drawn into the offscreen target.
    fn draw_scene(
        &mut self,
        renderer: &mut GlesRenderer,
        rw: i32,
        rh: i32,
        multiplier: f64,
        scene: &[DemiurgeElement],
    ) -> Result<GlesTexture, String> {
        let size = Size::<i32, Physical>::from((rw, rh));
        let damage = [Rectangle::from_size(size)];
        let mut target = self.ensure_offscreen(renderer, rw, rh, multiplier)?.clone();
        {
            let mut framebuffer = renderer.bind(&mut target).map_err(|e| format!("bind offscreen: {}", e))?;
            let mut frame = renderer
                .render(&mut framebuffer, size, Transform::Normal)
                .map_err(|e| format!("render offscreen: {}", e))?;
            frame
                .clear(Color32F::new(0.07, 0.07, 0.07, 1.0), &damage)
                .map_err(|e| format!("clear offscreen: {}", e))?;
            draw_render_elements(&mut frame, multiplier, scene, &damage)
                .map_err(|e| format!("draw offscreen: {}", e))?;
            let _ = frame.finish().map_err(|e| format!("finish offscreen: {}", e))?;
        }
        Ok(target)
    }

    fn ensure_narrowed(&mut self, renderer: &mut GlesRenderer, w: i32, h: i32) -> Result<&GlesTexture, String> {
        if self.narrowed_size != Some((w, h)) || self.narrowed.is_none() {
            let tex = renderer
                .create_buffer(Fourcc::Argb8888, Size::<i32, Buffer>::from((w, h)))
                .map_err(|e| format!("create_buffer({}x{}): {}", w, h, e))?;
            self.narrowed = Some(tex);
            self.narrowed_size = Some((w, h));
        }
        Ok(self.narrowed.as_ref().expect("just ensured"))
    }

    fn ensure_offscreen(&mut self, renderer: &mut GlesRenderer, rw: i32, rh: i32, multiplier: f64) -> Result<&GlesTexture, String> {
        if self.last_render_size != Some((rw, rh)) || self.offscreen.is_none() {
            // Argb8888 matches the SHM format clients use most often;
            // the GLES format the renderer maps it to is RGBA8.
            let tex = renderer
                .create_buffer(Fourcc::Argb8888, Size::<i32, Buffer>::from((rw, rh)))
                .map_err(|e| format!("create_buffer({}x{}): {}", rw, rh, e))?;
            self.offscreen = Some(tex);
            self.last_render_size = Some((rw, rh));
            tracing::info!("[dsr] allocated offscreen {}x{} (multiplier {})", rw, rh, multiplier);
        }
        Ok(self.offscreen.as_ref().expect("just ensured"))
    }
}

// A downscale's program, compiled once: None once the GPU has refused it,
// and the pass falls back to the bilinear downscale.
fn compiled(
    slot: &mut Option<Option<GlesTexProgram>>,
    renderer: &mut GlesRenderer,
    source: &str,
    names: &[UniformName<'_>],
    what: &str,
) -> Option<GlesTexProgram> {
    slot.get_or_insert_with(|| {
        renderer
            .compile_custom_texture_shader(source, names)
            .map_err(|e| tracing::warn!("[dsr] no {} downscale, bilinear instead: {}", what, e))
            .ok()
    })
    .clone()
}

// The whole of `texture` as one element covering the output's native size.
// The source is named: An element given a size and no source draws only
// that much of its texture, a texel to a pixel.
fn at_native(renderer: &mut GlesRenderer, texture: GlesTexture, native: Size<i32, Physical>) -> TextureRenderElement<GlesTexture> {
    let whole = Rectangle::from_size(texture.size().to_logical(1, Transform::Normal).to_f64());
    let buffer = TextureBuffer::from_texture(renderer, texture, 1, Transform::Normal, None);
    TextureRenderElement::from_texture_buffer(
        Point::from((0.0, 0.0)),
        &buffer,
        None,
        Some(whole),
        Some(Size::from((native.w, native.h))),
        Kind::Unspecified,
    )
}

// A Lanczos pass's uniforms: The source's size in texels, the axis it
// filters and how many source texels an output pixel spans along it.
fn uniforms(size: (i32, i32), axis: (f32, f32), ratio: f32) -> Vec<Uniform<'static>> {
    vec![
        Uniform::new("size", (size.0 as f32, size.1 as f32)),
        Uniform::new("axis", axis),
        Uniform::new("ratio", ratio),
    ]
}

// `scale` told to one surface, if it is not what the surface was last told.
fn tell(surface: &WlSurface, states: &SurfaceData, scale: f64) {
    send_surface_state(surface, states, scale.ceil() as i32, Transform::Normal);
    with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
}

// `scale` told to `root` and the surfaces under it.
fn tell_tree(root: &WlSurface, scale: f64) {
    with_surface_tree_downward(
        root,
        (),
        |_, _, _| TraversalAction::DoChildren(()),
        |surface, states, _| tell(surface, states, scale),
        |_, _, _| true,
    );
}

impl Wm {
    /// One monitor's pass; none for a monitor that is not there.
    pub fn sampling_of(&self, monitor: usize) -> Sampling {
        self.sampling.get(monitor).copied().unwrap_or_default()
    }

    // Each monitor's pass, from the `[[display]]` entry that matches it.
    pub(crate) fn sample_monitors(&mut self) {
        self.sampling = self
            .monitors
            .iter()
            .map(|m| Sampling::of(demiurge_core::config::display_for(&self.displays, &m.name)))
            .collect();
    }

    // The scale of the monitor showing the client's tag, else the first's.
    fn client_scale(&self, i: usize) -> f64 {
        let tag = self.clients[i].tag;
        self.sampling_of(self.active_tags.iter().position(|&t| t == tag).unwrap_or(0)).scale()
    }

    /// Tell a new surface the scale to render at before it has a place:
    /// That of the monitor with the focus, where a window opens.
    pub(crate) fn tell_scale(&self, surface: &WlSurface) {
        let scale = self.sampling_of(self.focused_monitor).scale();
        with_states(surface, |states| tell(surface, states, scale));
    }

    /// Tell a surface on `monitor`, and those under it, that monitor's scale.
    pub(crate) fn tell_scale_on(&self, surface: &WlSurface, monitor: usize) {
        tell_tree(surface, self.sampling_of(monitor).scale());
    }

    /// Tell a popup the scale of the window it opens from.
    pub(crate) fn tell_popup_scale(&self, popup: &PopupKind) {
        let Ok(root) = find_popup_root_surface(popup) else {
            return;
        };
        if let Some(i) = self.clients.iter().position(|c| c.toplevel.wl_surface().as_ref() == Some(&root)) {
            tell_tree(popup.wl_surface(), self.client_scale(i));
        }
    }

    /// Tell each window's surfaces, its popups' among them, the scale of
    /// the monitor showing it: As it is placed, as its tag goes to another
    /// monitor, and as a saved config gives a monitor another multiplier.
    pub(crate) fn tell_scales(&self) {
        for (i, c) in self.clients.iter().enumerate() {
            let scale = self.client_scale(i);
            if let Some(surface) = c.toplevel.wl_surface() {
                tell_tree(&surface, scale);
            }
            for (popup, _) in c.popups() {
                tell_tree(&popup, scale);
            }
        }
    }
}

impl FractionalScaleHandler for Wm {
    // The surface was told its scale as it was made, which the new object
    // has sent on.
    fn new_fractional_scale(&mut self, _surface: WlSurface) {}
}
smithay::delegate_fractional_scale!(Wm);
