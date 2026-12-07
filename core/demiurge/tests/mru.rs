// The most-recently-used ring and a cycle over it: Focus brings a window to
// the front and keeps it there once, a window gone leaves the ring, and a
// cycle walks its candidates either way round without reordering the ring
// until its target is focused.

use demiurge_core::{CycleState, MruRing};

fn ring(focused_in_order: &[u32]) -> MruRing<u32> {
    let mut ring = MruRing::new();
    for &window in focused_in_order {
        ring.on_focus(window);
    }
    ring
}

// A cycle begun over the ring as it stands, on the window in focus.
fn cycle(ring: &MruRing<u32>) -> CycleState<u32> {
    CycleState { candidates: ring.to_vec(), index: 0 }
}

#[test]
fn focus_brings_a_window_to_the_front() {
    assert_eq!(ring(&[1, 2, 3]).as_slice(), [3, 2, 1]);
    assert!(MruRing::<u32>::new().is_empty());
}

#[test]
fn a_window_focused_again_is_in_the_ring_once() {
    let mut ring = ring(&[1, 2, 3, 1]);
    assert_eq!(ring.as_slice(), [1, 3, 2]);
    ring.on_focus(1);
    ring.on_focus(1);
    assert_eq!(ring.as_slice(), [1, 3, 2], "the window in focus focused again moved the ring");
}

#[test]
fn a_window_gone_leaves_the_ring_and_one_never_in_it_changes_nothing() {
    let mut ring = ring(&[1, 2, 3]);
    ring.on_unmanage(2);
    assert_eq!(ring.as_slice(), [3, 1]);
    ring.on_unmanage(99);
    assert_eq!(ring.as_slice(), [3, 1]);
    ring.on_focus(4);
    assert_eq!(ring.as_slice(), [4, 3, 1], "a new window did not land at the front");
}

// A window opened takes the ring's end, once, and focus brings it to the
// front: One opened out of view does not go ahead of the windows in use.
#[test]
fn a_window_opened_takes_the_rings_end_until_it_is_focused() {
    let mut ring = ring(&[1, 2]);
    ring.on_open(3);
    ring.on_open(3);
    assert_eq!(ring.as_slice(), [2, 1, 3]);
    ring.on_open(2);
    assert_eq!(ring.as_slice(), [2, 1, 3], "a window in the ring was moved by its opening");
    ring.on_focus(3);
    assert_eq!(ring.as_slice(), [3, 2, 1]);
}

#[test]
fn the_ring_reads_as_a_slice() {
    let ring = ring(&[1, 2, 3]);
    assert_eq!((ring.len(), ring.first(), ring.iter().copied().max()), (3, Some(&3), Some(3)));
    assert_eq!(ring.iter().position(|&window| window == 1), Some(2));
}

// Forward, a cycle goes first to the window used before the one in focus;
// backward, to the one used longest ago.
#[test]
fn a_cycle_starts_at_the_window_used_before_or_at_the_oldest() {
    let ring = ring(&[1, 2, 3]);
    let mut forward = cycle(&ring);
    assert_eq!(forward.current(), Some(3));
    forward.advance(true);
    assert_eq!((forward.index, forward.current()), (1, Some(2)));
    let mut backward = cycle(&ring);
    backward.advance(false);
    assert_eq!((backward.index, backward.current()), (2, Some(1)));
}

#[test]
fn a_cycle_wraps_both_ways() {
    let mut cycle = cycle(&ring(&[1, 2, 3]));
    for expected in [2, 1, 3, 2] {
        cycle.advance(true);
        assert_eq!(cycle.current(), Some(expected));
    }
    for expected in [3, 1, 2] {
        cycle.advance(false);
        assert_eq!(cycle.current(), Some(expected));
    }
}

#[test]
fn a_cycle_over_fewer_than_two_windows_goes_nowhere() {
    let mut one = cycle(&ring(&[7]));
    one.advance(true);
    one.advance(false);
    assert_eq!((one.index, one.current()), (0, Some(7)));
    let mut none = cycle(&MruRing::new());
    none.advance(true);
    assert_eq!((none.index, none.current()), (0, None));
}

// The ring holds still while a cycle walks it, and the cycle's target
// focused is the ring's new front, the others in the order they were.
#[test]
fn a_cycle_reorders_nothing_until_its_target_is_focused() {
    let mut ring = ring(&[1, 2, 3]);
    let mut cycle = cycle(&ring);
    cycle.advance(true);
    cycle.advance(true);
    assert_eq!(ring.as_slice(), [3, 2, 1], "the ring moved under a cycle");
    ring.on_focus(cycle.current().unwrap());
    assert_eq!(ring.as_slice(), [1, 3, 2]);
}

// Alt+Tab pressed once and let go, twice over, goes to the window used
// before and back; pressed twice before it is let go, it reaches the one
// used before that.
#[test]
fn one_step_twice_goes_there_and_back_and_two_steps_reach_the_third() {
    let mut ring = ring(&[1, 2, 3]);
    for expected in [[2, 3, 1], [3, 2, 1]] {
        let mut step = cycle(&ring);
        step.advance(true);
        ring.on_focus(step.current().unwrap());
        assert_eq!(ring.as_slice(), expected);
    }
    let mut two = cycle(&ring);
    two.advance(true);
    two.advance(true);
    ring.on_focus(two.current().unwrap());
    assert_eq!(ring.as_slice(), [1, 3, 2]);
}
