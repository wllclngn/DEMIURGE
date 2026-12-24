// A Wayland client of a test's compositor: Its connection, the globals and
// the windows a test has of it, and everything the compositor said to it, in
// the order it came. Each object hears under the number it was made with, 0
// where a test has one of its kind.

use std::any::Any;
use std::io::Write;
use std::ops::RangeInclusive;
use std::os::fd::AsFd;
use std::time::Instant;

use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_keyboard::WlKeyboard;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_manager_v1::ExtSessionLockManagerV1;
use wayland_protocols::ext::session_lock::v1::client::ext_session_lock_v1::ExtSessionLockV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_management_output_v1::WpColorManagementOutputV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_feedback_v1::WpColorManagementSurfaceFeedbackV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_management_surface_v1::WpColorManagementSurfaceV1;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::WpColorManagerV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_creator_params_v1::WpImageDescriptionCreatorParamsV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_info_v1::WpImageDescriptionInfoV1;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::WpImageDescriptionV1;
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timer_v1::WpCommitTimerV1;
use wayland_protocols::wp::commit_timing::v1::client::wp_commit_timing_manager_v1::WpCommitTimingManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_manager_v1::WpFifoManagerV1;
use wayland_protocols::wp::fifo::v1::client::wp_fifo_v1::WpFifoV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::WpFractionalScaleV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1;
use wayland_protocols::wp::idle_inhibit::zv1::client::zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::ZwpLinuxDmabufFeedbackV1;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;
use wayland_protocols::wp::presentation_time::client::wp_presentation::WpPresentation;
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::WpPresentationFeedback;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::text_input::zv3::client::zwp_text_input_v3::ZwpTextInputV3;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_token_v1::XdgActivationTokenV1;
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::decoration::zv1::client::zxdg_toplevel_decoration_v1::ZxdgToplevelDecorationV1;
use wayland_protocols::xdg::shell::client::xdg_popup::XdgPopup;
use wayland_protocols::xdg::shell::client::xdg_positioner::XdgPositioner;
use wayland_protocols::xdg::shell::client::xdg_surface::{self, XdgSurface};
use wayland_protocols::xdg::shell::client::xdg_toplevel::{self, XdgToplevel};
use wayland_protocols::xdg::shell::client::xdg_wm_base::{self, XdgWmBase};
use wayland_protocols_misc::server_decoration::client::org_kde_kwin_server_decoration::OrgKdeKwinServerDecoration;
use wayland_protocols_misc::server_decoration::client::org_kde_kwin_server_decoration_manager::OrgKdeKwinServerDecorationManager;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2::ZwpInputMethodV2;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::ZwlrGammaControlV1;

use super::{Demiurge, WAIT};

/// What takes one event out of those heard and makes something of it:
/// `pick!(wl_callback::Event::Done { .. } => ())`.
macro_rules! pick {
    ($event:pat => $made:expr) => {
        |event: &_| match event {
            $event => Some($made),
            _ => None,
        }
    };
}
pub(crate) use pick;

// One thing the compositor said, to the object numbered `to`.
struct Said {
    to: usize,
    at: Instant,
    event: Box<dyn Any>,
}

/// Everything a client has heard.
#[derive(Default)]
pub struct Heard(Vec<Said>);

impl Heard {
    fn keep(&mut self, to: usize, event: impl Any) {
        self.0.push(Said { to, at: Instant::now(), event: Box::new(event) });
    }

    /// What `pick` makes of each event the object `of` heard, oldest first.
    pub fn all<E: 'static, T>(&self, of: usize, pick: impl Fn(&E) -> Option<T>) -> Vec<T> {
        self.0.iter().filter(|said| said.to == of).filter_map(|said| pick(said.event.downcast_ref()?)).collect()
    }

    /// Of the last one it takes.
    pub fn last<E: 'static, T>(&self, of: usize, pick: impl Fn(&E) -> Option<T>) -> Option<T> {
        self.0.iter().rev().filter(|said| said.to == of).find_map(|said| pick(said.event.downcast_ref()?))
    }

    /// The size a window's last configure gives it; none where it picks its
    /// own.
    pub fn size(&self, window: usize) -> Option<(i32, i32)> {
        self.last(window, pick!(xdg_toplevel::Event::Configure { width, height, .. } => (*width, *height)))
            .filter(|&(w, h)| w > 0 && h > 0)
    }

    /// Whether that configure gives it `state`.
    pub fn is(&self, window: usize, state: xdg_toplevel::State) -> bool {
        self.last(window, pick!(xdg_toplevel::Event::Configure { states, .. } => words(states)))
            .is_some_and(|states| states.contains(&(state as u32)))
    }

    /// How many frames the client was asked for.
    pub fn frames(&self) -> usize {
        self.all(0, pick!(wl_callback::Event::Done { .. } => ())).len()
    }
}

/// The values of a Wayland array of 32-bit ones.
pub fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.chunks_exact(4).map(|word| u32::from_ne_bytes(word.try_into().unwrap())).collect()
}

macro_rules! hears {
    ($($object:ty)*) => {$(
        impl Dispatch<$object, usize> for Heard {
            fn event(heard: &mut Self, _: &$object, event: <$object as Proxy>::Event, to: &usize, _: &Connection, _: &QueueHandle<Self>) {
                heard.keep(*to, event);
            }
        }
    )*};
}

hears! {
    WlBuffer WlCallback WlCompositor WlKeyboard WlOutput WlSeat WlShm WlShmPool WlSurface
    XdgPopup XdgPositioner XdgToplevel XdgActivationTokenV1 XdgActivationV1
    ExtSessionLockManagerV1 ExtSessionLockV1
    WpColorManagementOutputV1 WpColorManagementSurfaceFeedbackV1 WpColorManagementSurfaceV1 WpColorManagerV1
    WpImageDescriptionCreatorParamsV1 WpImageDescriptionInfoV1 WpImageDescriptionV1
    WpCommitTimerV1 WpCommitTimingManagerV1 WpFifoManagerV1 WpFifoV1 WpPresentation WpPresentationFeedback
    WpFractionalScaleManagerV1 WpFractionalScaleV1 ZwpLinuxDmabufFeedbackV1 ZwpLinuxDmabufV1
    ZwpIdleInhibitManagerV1 ZwpIdleInhibitorV1
    ZwpInputMethodManagerV2 ZwpInputMethodV2 ZwpTextInputManagerV3 ZwpTextInputV3
    ZxdgDecorationManagerV1 ZxdgToplevelDecorationV1 OrgKdeKwinServerDecoration OrgKdeKwinServerDecorationManager
    ZwlrGammaControlManagerV1 ZwlrGammaControlV1
}

// The two a client has to answer, or it is taken for dead or never shown.
impl Dispatch<XdgWmBase, usize> for Heard {
    fn event(_: &mut Self, base: &XdgWmBase, event: xdg_wm_base::Event, _: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_wm_base::Event::Ping { serial } = event {
            base.pong(serial);
        }
    }
}

impl Dispatch<XdgSurface, usize> for Heard {
    fn event(heard: &mut Self, surface: &XdgSurface, event: xdg_surface::Event, to: &usize, _: &Connection, _: &QueueHandle<Self>) {
        if let xdg_surface::Event::Configure { serial } = event {
            surface.ack_configure(serial);
        }
        heard.keep(*to, event);
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Heard {
    fn event(_: &mut Self, _: &WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

/// A window, by the objects it is made of.
pub struct Window {
    pub surface: WlSurface,
    pub xdg: XdgSurface,
    pub toplevel: XdgToplevel,
}

pub struct Client {
    pub conn: Connection,
    pub globals: GlobalList,
    pub queue: EventQueue<Heard>,
    pub qh: QueueHandle<Heard>,
    pub heard: Heard,
}

impl Client {
    pub fn of(demiurge: &Demiurge) -> Self {
        let conn = demiurge.connect();
        let (globals, queue) = registry_queue_init::<Heard>(&conn).expect("the compositor's globals");
        let qh = queue.handle();
        Self { conn, globals, queue, qh, heard: Heard::default() }
    }

    /// The global of the kind `I`, at the newest of `versions` there is.
    pub fn bind<I>(&self, versions: RangeInclusive<u32>) -> I
    where
        I: Proxy + 'static,
        Heard: Dispatch<I, usize>,
    {
        self.globals.bind(&self.qh, versions, 0).unwrap_or_else(|e| panic!("bind {}: {e}", I::interface().name))
    }

    pub fn roundtrip(&mut self) {
        self.queue.roundtrip(&mut self.heard).expect("roundtrip");
    }

    /// Round trips until `done` says so of what was heard.
    pub fn until(&mut self, what: &str, done: impl Fn(&Heard) -> bool) {
        let deadline = Instant::now() + WAIT;
        while !done(&self.heard) {
            assert!(Instant::now() < deadline, "waited in vain for {what}");
            self.queue.roundtrip(&mut self.heard).unwrap_or_else(|e| panic!("waiting for {what}: {e}"));
        }
    }

    /// What `pick` makes of the last event it takes, once the object `of`
    /// has heard one.
    pub fn hears<E: 'static, T>(&mut self, what: &str, of: usize, pick: impl Fn(&E) -> Option<T>) -> T {
        self.until(what, |heard| heard.last(of, &pick).is_some());
        self.heard.last(of, &pick).unwrap()
    }

    pub fn surface(&self, n: usize) -> WlSurface {
        self.bind::<WlCompositor>(4..=6).create_surface(&self.qh, n)
    }

    /// `surface` made a window, its first commit still to come.
    pub fn window_on(&self, surface: WlSurface, n: usize) -> Window {
        let xdg = self.bind::<XdgWmBase>(1..=6).get_xdg_surface(&surface, &self.qh, n);
        let toplevel = xdg.get_toplevel(&self.qh, n);
        Window { surface, xdg, toplevel }
    }

    pub fn window(&self, n: usize) -> Window {
        self.window_on(self.surface(n), n)
    }

    /// When a window heard its first configure, once it has.
    pub fn configured(&mut self, n: usize) -> Instant {
        let first = |heard: &Heard| heard.0.iter().find(|said| said.to == n && said.event.is::<xdg_surface::Event>()).map(|said| said.at);
        self.until("a window's first configure", |heard| first(heard).is_some());
        first(&self.heard).unwrap()
    }

    /// The size a window is given, once it is given one.
    pub fn sized(&mut self, n: usize) -> (i32, i32) {
        self.until("a window's size", |heard| heard.size(n).is_some());
        self.heard.size(n).unwrap()
    }

    /// A window past its first commit, which carries no buffer, and the
    /// configure that answers it.
    pub fn open(&mut self, n: usize) -> Window {
        let window = self.window(n);
        window.surface.commit();
        self.configured(n);
        window
    }

    /// A picture `w` by `h`, its pixels XRGB, four bytes each.
    pub fn picture(&self, (w, h): (i32, i32), pixels: &[u8]) -> WlBuffer {
        let mut memory = tempfile::tempfile().expect("a picture's memory");
        memory.write_all(pixels).expect("write a picture");
        let pool = self.bind::<WlShm>(1..=1).create_pool(memory.as_fd(), w * h * 4, &self.qh, 0);
        pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Xrgb8888, &self.qh, 0)
    }

    /// `picture` shown in `window`, and the next frame asked for.
    pub fn paint(&self, window: &Window, picture: &WlBuffer) {
        window.surface.attach(Some(picture), 0, 0);
        window.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
        window.surface.frame(&self.qh, 0);
        window.surface.commit();
    }
}
