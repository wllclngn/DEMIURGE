use demiurge_core::layout::{Layout, Zoom};
use demiurge_core::monitor::{Monitor, Monitors, view};

#[test]
fn a_tag_shown_elsewhere_swaps_monitors() {
    let mut tags = vec![0, 1];
    assert!(view(&mut tags, 0, 1));
    assert_eq!(tags, vec![1, 0]);
}

#[test]
fn a_hidden_tag_replaces_the_monitors_own() {
    let mut tags = vec![0, 1];
    assert!(view(&mut tags, 1, 4));
    assert_eq!(tags, vec![0, 4]);
}

#[test]
fn a_monitor_already_showing_the_tag_is_unchanged() {
    let mut tags = vec![2, 3];
    assert!(!view(&mut tags, 0, 2));
    assert_eq!(tags, vec![2, 3]);
    assert!(!view(&mut tags, 5, 1), "a monitor that is not there");
}

#[test]
fn only_a_tiled_window_floats_out_to_zoom() {
    let at = (10, 20, 300, 200);
    assert!(Zoom::new(at, false, Layout::Tile).floated);
    assert!(Zoom::new(at, false, Layout::Monocle).floated);
    assert!(!Zoom::new(at, true, Layout::Tile).floated);
    assert!(!Zoom::new(at, false, Layout::Floating).floated);
    assert_eq!(Zoom::new(at, false, Layout::Tile).geometry, at);
}

// Monitors, the list of them that is never empty.

fn mk(name: &str, x: i32, y: i32, w: u32, h: u32) -> Monitor {
    Monitor {
        name: name.into(),
        x,
        y,
        width: w,
        height: h,
    }
}

#[test]
fn try_new_rejects_empty() {
    assert!(Monitors::try_new(Vec::new()).is_none());
}

#[test]
fn try_new_accepts_non_empty() {
    let m = Monitors::try_new(vec![mk("DP-1", 0, 0, 1920, 1080)]).expect("non-empty");
    assert_eq!(m.len(), 1);
    assert_eq!(m.first().name, "DP-1");
}

#[test]
fn single_yields_one_element() {
    let m = Monitors::single(mk("HDMI-A-0", 0, 0, 2560, 1440));
    assert_eq!(m.len(), 1);
    assert_eq!(m.first().width, 2560);
}

#[test]
fn first_returns_head_with_multiple_elements() {
    let m = Monitors::try_new(vec![
        mk("DP-1", 0, 0, 1920, 1080),
        mk("DP-2", 1920, 0, 2560, 1440),
    ])
    .unwrap();
    assert_eq!(m.first().name, "DP-1");
    assert_eq!(m.len(), 2);
}

#[test]
fn deref_to_slice_supports_iter() {
    let m = Monitors::try_new(vec![
        mk("a", 0, 0, 100, 100),
        mk("b", 100, 0, 100, 100),
    ])
    .unwrap();
    let names: Vec<&str> = m.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, vec!["a", "b"]);
}

#[test]
fn equality_is_elementwise() {
    let a = Monitors::single(mk("DP-1", 0, 0, 1920, 1080));
    let b = Monitors::single(mk("DP-1", 0, 0, 1920, 1080));
    let c = Monitors::single(mk("DP-1", 0, 0, 2560, 1440));
    assert_eq!(a, b);
    assert_ne!(a, c);
}
