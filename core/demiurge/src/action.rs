// The verb set the compositor exposes to the user via keybindings: "view
// tag 2" / "spawn kitty" / "toggle fullscreen". The dispatch (the xkb
// keymap and the seat's bindings) lives in demiurge's keys module.

#[derive(Debug, Clone)]
pub enum Action {
    Spawn(String),
    CloseWindow,
    Quit,
    MruNext,
    MruPrev,
    MruNextGlobal,
    MruPrevGlobal,
    ViewTag(usize),
    ViewPrevTag,
    ViewNextTag,
    MoveToTag(usize),
    ToggleAbove,
    ToggleFullscreen,
    // Fill the work area below the bar with the focused window, and put it
    // back where it was.
    ZoomIn,
    ZoomOut,
    // Hide the focused window on its tag; the tag menu brings it back.
    Minimize,
    ToggleLayout,
    RunPrompt,
    Screenshot,
    Lock,
    // The session's own verbs, demiurge's: The system menu under the
    // bar's logo, whose rows are any of these verbs; the version, host and
    // kernel in the bar; the config in an editor; SIGKILL to the focused
    // window's process; and [session]'s sleep, behind the lock, restart
    // and shut_down.
    SystemMenu,
    About,
    Settings,
    ForceQuit,
    Sleep,
    Restart,
    ShutDown,
    // System controls. Each one shells out to its CLI (wpctl, brightnessctl,
    // playerctl), reads the new state, and fires a bar notification.
    VolumeUp,
    VolumeDown,
    VolumeMute,
    VolumeMicMute,
    BrightnessUp,
    BrightnessDown,
    MediaPlayPause,
    MediaNext,
    MediaPrev,
}
