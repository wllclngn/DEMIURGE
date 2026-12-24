// Input from either backend, through one handler. A press that matches
// a keybind runs as an action instead of reaching the client;
// Ctrl+Alt+F1 to F12 (the XF86Switch_VT keysyms) switch VTs. A key the
// compositor takes reaches no window to repeat it, so the compositor
// repeats the ones that step while they are held. A modifier bound alone
// acts as it is let go, pressed by itself with nothing between. The pointer
// goes to the surface under it, and a press focuses the window it lands
// on (click to focus). For mouse-look, a mouse's motion also
// reaches the surface under the pointer as relative motion, and a surface
// may lock the pointer in place or confine it to a region of itself while
// it has the pointer.

use std::time::Duration;

use smithay::backend::input::{
    AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, InputBackend, InputEvent, KeyState,
    KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
};
use smithay::desktop::WindowSurfaceType;
use smithay::desktop::utils::under_from_surface_tree;
use smithay::input::keyboard::{FilterResult, Keycode, ModifiersState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, PointerHandle, RelativeMotionEvent};
use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use smithay::wayland::pointer_constraints::{PointerConstraint, with_pointer_constraint};
use smithay::wayland::seat::WaylandFocus;

use demiurge_core::Action;

use crate::focus::Focus;
use crate::menu::Kind;
use crate::wm::{Toplevel, Wm};

const SWITCH_VT_1: u32 = 0x1008_FE01;
const SWITCH_VT_12: u32 = 0x1008_FE0C;

enum Intercept {
    Action(Action),
    Vt(i32),
    Prompt(u32),
    Menu(u32),
}

// What a held key's press did, which it does again as it repeats.
#[derive(Clone)]
enum Again {
    Action(Action),
    Prompt(u32),
    Menu(u32),
}

// The key held that acts again while it is held.
pub(crate) struct Held {
    keycode: Keycode,
    // Super, Alt, Control and Shift as its press found them.
    mods: [bool; 4],
    again: Again,
    timer: Option<RegistrationToken>,
}

fn chord(mods: &ModifiersState) -> [bool; 4] {
    [mods.logo, mods.alt, mods.ctrl, mods.shift]
}

// What lies under a point: The focus there (a surface, or an X11 window
// as itself) and its origin, and the managed client it belongs to.
pub struct Under {
    pub focus: Focus,
    pub origin: Point<f64, Logical>,
    pub client: Option<u64>,
}

impl Wm {
    pub fn process_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        // A device gone is nobody's input: A wireless mouse going to sleep
        // would light the screen, and so would one on a monitor's own hub as
        // that monitor is switched off.
        if !matches!(event, InputEvent::DeviceRemoved { .. }) {
            self.input_seen();
        }
        match event {
            InputEvent::Keyboard { event } => self.key(event.key_code(), event.state(), event.time_msec()),
            InputEvent::PointerMotion { event } => {
                let relative =
                    RelativeMotionEvent { delta: event.delta(), delta_unaccel: event.delta_unaccel(), utime: event.time() };
                self.pointer_moved(self.pointer_location + event.delta(), Some(relative), event.time_msec());
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let mon = self.monitors.first();
                let to = event.position_transformed((mon.width as i32, mon.height as i32).into())
                    + Point::from((mon.x as f64, mon.y as f64));
                self.pointer_moved(to, None, event.time_msec());
            }
            InputEvent::PointerButton { event } => self.pointer_button(event.button_code(), event.state(), event.time_msec()),
            InputEvent::PointerAxis { event } => self.pointer_axis::<B>(&event),
            _ => {}
        }
    }

    pub fn key(&mut self, keycode: Keycode, state: KeyState, time: u32) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        // Under the lock a key is the lock's, whatever grab a client took.
        if self.locked() {
            self.end_grabs();
        }
        let ctrl = keyboard.modifier_state().ctrl;
        // The filter only decides; the action runs after input() returns,
        // since acting inside it would reenter the keyboard state input()
        // holds (handle_action can move focus).
        let mut alone = None;
        let hit = keyboard.input::<Intercept, _>(
            self,
            keycode,
            state,
            SERIAL_COUNTER.next_serial(),
            time,
            |wm, mods, handle| {
                if state != KeyState::Pressed {
                    return FilterResult::Forward;
                }
                let sym = handle.modified_sym().raw();
                if (SWITCH_VT_1..=SWITCH_VT_12).contains(&sym) {
                    return FilterResult::Intercept(Intercept::Vt((sym - SWITCH_VT_1 + 1) as i32));
                }
                // Locked, or with a layer surface holding the keyboard, no
                // keybind runs: Every key goes to the locker or the layer,
                // as to an X11 client's keyboard grab. A VT switch only
                // reaches a console that asks for a login.
                if wm.locked() || wm.exclusive_layer.is_some() {
                    return FilterResult::Forward;
                }
                // A modifier bound alone acts as its key is let go, so its
                // press goes where any modifier's does.
                let bound = crate::keys::match_binding(&wm.bindings, mods, &handle);
                alone = bound.filter(|bind| bind.alone).map(|bind| bind.action.clone());
                // A menu, then the run prompt, take every key while open.
                if wm.menu.is_some() {
                    return FilterResult::Intercept(Intercept::Menu(sym));
                }
                if wm.prompt.is_some() {
                    return FilterResult::Intercept(Intercept::Prompt(sym));
                }
                match bound.filter(|bind| !bind.alone) {
                    Some(bind) => FilterResult::Intercept(Intercept::Action(bind.action.clone())),
                    None => FilterResult::Forward,
                }
            },
        );
        // Ctrl has its say in what a drag does (action_choice), and the window
        // under it is asked again as it hears of the pointer.
        if self.carrying && keyboard.modifier_state().ctrl != ctrl {
            self.pointer_to(self.pointer_location, time);
        }
        // An Alt+Tab cycle ends as its modifier is let go; the release still
        // reaches the window, which saw the press.
        if state == KeyState::Released && self.cycle.is_some() {
            let mods = keyboard.modifier_state();
            if !mods.alt && !mods.logo {
                self.finish_cycle();
            }
        }
        // A held key repeats until it is let go, another key is pressed or
        // a modifier it was pressed with is let go.
        let mods = chord(&keyboard.modifier_state());
        if state == KeyState::Pressed || self.held.as_ref().is_some_and(|held| held.keycode == keycode || held.mods != mods) {
            self.let_go();
        }
        let again = match hit {
            Some(Intercept::Action(action)) => {
                self.handle_action(&action);
                action.repeats().then_some(Again::Action(action))
            }
            Some(Intercept::Prompt(sym)) => self.prompt_key(sym).then_some(Again::Prompt(sym)),
            Some(Intercept::Menu(sym)) => self.menu_key(sym).then_some(Again::Menu(sym)),
            Some(Intercept::Vt(vt)) => {
                if let Some(rt) = self.runtime.as_mut() {
                    rt.backend.change_vt(vt);
                }
                None
            }
            None => None,
        };
        if let Some(again) = again {
            self.hold(Held { keycode, mods, again, timer: None });
        }
        // A modifier bound alone is armed as it goes down with no other key
        // and no button held, and any key pressed after it disarms it.
        match state {
            KeyState::Pressed => {
                let held = |wm: &Wm| wm.drag.is_some() || wm.seat.get_pointer().is_some_and(|pointer| pointer.is_grabbed());
                self.tap = alone.filter(|_| keyboard.pressed_keys().len() == 1 && !held(self)).map(|action| (keycode, action));
            }
            KeyState::Released => {
                if let Some((_, action)) = self.tap.take_if(|(armed, _)| *armed == keycode) {
                    self.tapped(&action);
                }
            }
        }
    }

    // A modifier bound alone was pressed and let go by itself: Its bind
    // acts where a key's would, under no lock, layer, menu or prompt. The
    // one that opens Tux's menu closes it too, the menu or what it asks.
    fn tapped(&mut self, action: &Action) {
        if self.locked() || self.exclusive_layer.is_some() {
            return;
        }
        match self.menu.as_ref().map(|open| open.kind) {
            None if self.prompt.is_none() => self.handle_action(action),
            Some(Kind::System | Kind::Asking) if matches!(action, Action::SystemMenu) => self.close_menu(),
            _ => {}
        }
    }

    // The key just pressed acts again while it is held: After
    // [input.keyboard]'s delay, then at its rate.
    fn hold(&mut self, mut held: Held) {
        if let Some(rt) = self.runtime.as_ref() {
            held.timer = rt
                .handle
                .insert_source(Timer::from_duration(self.repeat.0), |_, _, wm| {
                    wm.key_repeat().map_or(TimeoutAction::Drop, TimeoutAction::ToDuration)
                })
                .ok();
        }
        self.held = Some(held);
    }

    // The held key repeats no more.
    fn let_go(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if let (Some(timer), Some(rt)) = (held.timer, self.runtime.as_ref()) {
            rt.handle.remove(timer);
        }
    }

    /// The held key acts again, as its timer calls for: The wait until it
    /// next does, and none once no key is held or what it acted on is gone,
    /// the menu closed, the prompt run or the session locked.
    pub fn key_repeat(&mut self) -> Option<Duration> {
        let again = self.held.as_ref()?.again.clone();
        // Its own again only where a press of it would still be, in the
        // filter's order: The lock or a layer, a menu, the prompt, a bind.
        let ours = !self.locked() && self.exclusive_layer.is_none();
        let (menu, prompt) = (self.menu.is_some(), self.prompt.is_some());
        let acted = ours
            && match again {
                Again::Menu(sym) => self.menu_key(sym),
                Again::Prompt(sym) => !menu && self.prompt_key(sym),
                Again::Action(action) => {
                    let bound = !menu && !prompt;
                    // A step whose commands still run is not started again
                    // over them: The key repeats as fast as they finish.
                    if bound && self.notices_due == 0 {
                        self.handle_action(&action);
                    }
                    bound
                }
            };
        if !acted {
            // Its timer ends with this None.
            self.held = None;
            return None;
        }
        Some(self.repeat.1)
    }

    // Motion toward `to`: Its relative part, from a mouse, to the surface
    // under the pointer, then the pointer itself there unless that
    // surface's lock holds it or its confinement keeps it out.
    pub fn pointer_moved(&mut self, to: Point<f64, Logical>, relative: Option<RelativeMotionEvent>, time: u32) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        if let Some(event) = relative.filter(|_| self.drag.is_none()) {
            let focus = self.under(self.pointer_location).map(|u| (u.focus, u.origin));
            pointer.relative_motion(self, focus, &event);
        }
        if self.drag.is_none() && self.constrained(&pointer, to) {
            pointer.frame(self);
            return;
        }
        self.pointer_to(to, time);
    }

    // Whether the active constraint on the surface with the pointer keeps
    // it from `to`: A lock always, a confinement once `to` leaves the
    // surface or the region it was given.
    fn constrained(&self, pointer: &PointerHandle<Wm>, to: Point<f64, Logical>) -> bool {
        let Some(under) = self.under(self.pointer_location) else {
            return false;
        };
        let Some(surface) = under.focus.wl_surface().map(|s| s.into_owned()) else {
            return false;
        };
        // Read out under the surface's state, which smithay holds while the
        // constraint is looked at: Finding what is under `to` takes it
        // again.
        let active = with_pointer_constraint(&surface, pointer, |c| {
            c.filter(|c| c.is_active()).map(|c| match &*c {
                PointerConstraint::Locked(_) => None,
                PointerConstraint::Confined(_) => Some(c.region().cloned()),
            })
        });
        match active {
            None => false,
            Some(None) => true,
            Some(Some(region)) => {
                let same = self.under(to).and_then(|u| u.focus.wl_surface().map(|s| s.into_owned())) == Some(surface);
                !same || region.is_some_and(|r| !r.contains((to - under.origin).to_i32_round()))
            }
        }
    }

    // The origin of `surface` if it is the one under the pointer.
    pub(crate) fn focused_origin(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        let under = self.under(self.pointer_location)?;
        (under.focus.wl_surface().as_deref() == Some(surface)).then_some(under.origin)
    }

    // Turn on the constraint on `surface` if the pointer is on it and
    // inside the region the constraint was given.
    pub(crate) fn activate_constraint(&self, surface: &WlSurface, pointer: &PointerHandle<Wm>) {
        let Some(origin) = self.focused_origin(surface) else {
            return;
        };
        with_pointer_constraint(surface, pointer, |c| {
            let Some(c) = c.filter(|c| !c.is_active()) else {
                return;
            };
            if c.region().is_none_or(|r| r.contains((self.pointer_location - origin).to_i32_round())) {
                c.activate();
            }
        });
    }

    // The pointer's focus recomputed where it stands, once windows have
    // mapped, gone or moved under it: A game mapping under a still pointer
    // is entered, and can take its pointer lock, without the mouse moving.
    pub(crate) fn refresh_pointer_focus(&mut self, time: u32) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let focus = self.under(self.pointer_location).map(|u| (u.focus, u.origin));
        if focus.as_ref().map(|(f, _)| f) == pointer.current_focus().as_ref() {
            return;
        }
        let entered = focus.as_ref().and_then(|(f, _)| f.wl_surface().map(|s| s.into_owned()));
        let motion = MotionEvent { location: self.pointer_location, serial: SERIAL_COUNTER.next_serial(), time };
        pointer.motion(self, focus, &motion);
        pointer.frame(self);
        if let Some(surface) = entered {
            self.activate_constraint(&surface, &pointer);
        }
    }

    fn pointer_to(&mut self, to: Point<f64, Logical>, time: u32) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        // Kept on the monitors, on the one nearest where it was headed,
        // which becomes the focused monitor.
        let gap = |m: &demiurge_core::Monitor| {
            let dx = (m.x as f64 - to.x).max(to.x - (m.x + m.width as i32 - 1) as f64).max(0.0);
            let dy = (m.y as f64 - to.y).max(to.y - (m.y + m.height as i32 - 1) as f64).max(0.0);
            dx * dx + dy * dy
        };
        let (index, mon) =
            self.monitors.iter().enumerate().min_by(|a, b| gap(a.1).total_cmp(&gap(b.1))).expect("a monitor");
        let x = to.x.clamp(mon.x as f64, (mon.x + mon.width as i32 - 1) as f64);
        let y = to.y.clamp(mon.y as f64, (mon.y + mon.height as i32 - 1) as f64);
        self.focused_monitor = index;
        self.pointer_location = (x, y).into();
        self.pointer_stirred();
        // A drag or a menu holds the pointer.
        let held = self.drag.is_some() || self.menu.is_some();
        let focus = if held { None } else { self.under(self.pointer_location).map(|u| (u.focus, u.origin)) };
        let entered = focus.as_ref().and_then(|(f, _)| f.wl_surface().map(|s| s.into_owned()));
        let motion = MotionEvent { location: self.pointer_location, serial: SERIAL_COUNTER.next_serial(), time };
        pointer.motion(self, focus.clone(), &motion);
        // The grab of a menu its client has closed ends on a motion and
        // keeps it, the pointer left where it was: It is moved again.
        if pointer.current_location() != self.pointer_location {
            pointer.motion(self, focus, &motion);
        }
        pointer.frame(self);
        if let Some(surface) = entered {
            self.activate_constraint(&surface, &pointer);
        }
        if self.drag.is_some() {
            self.drag_to(self.pointer_location);
        }
        if self.menu.is_some() {
            self.menu_hover();
        }
        self.queue_redraw();
    }

    pub fn pointer_button(&mut self, button: u32, state: ButtonState, time: u32) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        // A modifier held over a button is not let go by itself.
        self.tap = None;
        // Under the lock a press is the lock's: It reaches no grab, and
        // below neither the bar, a title bar nor a window to drag.
        let locked = self.locked();
        if locked {
            self.end_grabs();
        }
        // A menu holds the pointer: A press picks or closes, and no button
        // reaches a window while it is open.
        if self.menu.is_some() {
            if state == ButtonState::Pressed {
                self.menu_press();
            }
            return;
        }
        // A release ends a drag; a Super drag's press never reached the
        // window, so neither does its release, nor any press while it lasts.
        if self.drag.is_some() {
            if state == ButtonState::Pressed {
                return;
            }
            let forwarded = self.drag.as_ref().is_some_and(|drag| drag.forwarded);
            self.end_drag();
            self.queue_redraw();
            if !forwarded {
                return;
            }
        } else if state == ButtonState::Pressed
            && !locked
            && !pointer.is_grabbed()
            && self.front_layer_under(self.pointer_location).is_none()
            && (self.bar_press(button) || self.super_drag(button) || self.title_press(button))
        {
            self.queue_redraw();
            return;
        }
        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            if let Some(id) = self.under(self.pointer_location).and_then(|u| u.client) {
                if self.focused != Some(id) {
                    self.focus_client(id);
                    self.queue_redraw();
                }
            }
        }
        let event = ButtonEvent { button, state, serial: SERIAL_COUNTER.next_serial(), time };
        pointer.button(self, &event);
        pointer.frame(self);
    }

    fn pointer_axis<B: InputBackend>(&mut self, event: &B::PointerAxisEvent) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        // Nor one held over the wheel.
        self.tap = None;
        // A menu holds the pointer: The wheel is its own, and no window's.
        let turned = event
            .amount(Axis::Vertical)
            .unwrap_or_else(|| event.amount_v120(Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.0);
        if self.menu_wheel(turned) {
            return;
        }
        let source = event.source();
        let mut frame = AxisFrame::new(event.time_msec()).source(source);
        for axis in [Axis::Horizontal, Axis::Vertical] {
            // A wheel reports in v120 steps alone; 15 is libinput's degrees
            // per notch.
            let amount = event
                .amount(axis)
                .unwrap_or_else(|| event.amount_v120(axis).unwrap_or(0.0) * 15.0 / 120.0);
            if amount != 0.0 {
                frame = frame.relative_direction(axis, event.relative_direction(axis)).value(axis, amount);
                if let Some(v120) = event.amount_v120(axis) {
                    frame = frame.v120(axis, v120 as i32);
                }
            } else if source == AxisSource::Finger {
                frame = frame.stop(axis);
            }
        }
        pointer.axis(self, frame);
        pointer.frame(self);
    }

    // What is under `at`, searched front to back as frames are drawn.
    pub fn under(&self, at: Point<f64, Logical>) -> Option<Under> {
        if self.locked() {
            return self.lock_surfaces.iter().find_map(|(s, _)| {
                under_from_surface_tree(s.wl_surface(), at, (0, 0), WindowSurfaceType::ALL)
                    .map(|(surface, origin)| Under { focus: Focus::Surface(surface), origin: origin.to_f64(), client: None })
            });
        }
        self.front_layer_under(at).or_else(|| self.windows_under(at)).or_else(|| self.back_layer_under(at))
    }

    // The window, popup or X11 menu under `at`, front first.
    fn windows_under(&self, at: Point<f64, Logical>) -> Option<Under> {
        let hit = |surface: &WlSurface, origin: Point<i32, Logical>, client: Option<u64>| {
            under_from_surface_tree(surface, at, origin, WindowSurfaceType::ALL).map(|(surface, origin)| Under {
                focus: Focus::Surface(surface),
                origin: origin.to_f64(),
                client,
            })
        };
        // An X11 window takes the pointer as itself, not as its surface.
        let as_x11 = |under: Under, window: &smithay::xwayland::X11Surface| Under { focus: Focus::X11(window.clone()), ..under };
        self.x11_surfaces
            .iter()
            .filter(|x| x.is_mapped() && x.is_override_redirect())
            .find_map(|x| hit(&x.wl_surface()?, x.geometry().loc, None).map(|u| as_x11(u, x)))
            .or_else(|| {
                self.stacking().into_iter().find_map(|c| {
                    c.popups().iter().find_map(|(popup, origin)| hit(popup, *origin, Some(c.id))).or_else(|| {
                        let under = hit(&c.toplevel.wl_surface()?, c.surface_origin(), Some(c.id))?;
                        Some(match &c.toplevel {
                            Toplevel::X11(window) => as_x11(under, window),
                            Toplevel::Xdg(_) => under,
                        })
                    })
                })
            })
    }
}
