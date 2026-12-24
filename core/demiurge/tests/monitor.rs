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
fn monitors_are_a_list_of_at_least_one() {
    assert!(Monitors::try_new(Vec::new()).is_none());

    let (dp1, dp2) = (mk("DP-1", 0, 0, 1920, 1080), mk("DP-2", 1920, 0, 2560, 1440));
    let two = Monitors::try_new(vec![dp1.clone(), dp2.clone()]).expect("a list of two");
    assert_eq!(two.first(), &dp1);
    assert_eq!(*two, [dp1.clone(), dp2]);

    let one = Monitors::single(dp1.clone());
    assert_eq!(*one, [dp1]);
    assert_ne!(one, Monitors::single(mk("DP-1", 0, 0, 2560, 1440)), "a monitor of another size is the same one");
}
