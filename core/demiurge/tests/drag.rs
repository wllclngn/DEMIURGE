// A resize by its edges: The geometry a drag of them gives, the opposite
// edges held, the bar kept clear and the window no smaller than its
// minimum.

use demiurge_core::drag::{Edges, resize_geometry};

const BAR: i32 = 24;

#[test]
fn bottom_right_resize_grows_from_the_fixed_origin() {
    let g = resize_geometry(Edges::BOTTOM_RIGHT, (100, 100, 400, 300), 50, -20, BAR);
    assert_eq!(g, (100, 100, 450, 280));
}

#[test]
fn left_edge_moves_while_right_edge_holds() {
    let left = Edges { left: true, top: false, right: false, bottom: false };
    let (x, _, w, _) = resize_geometry(left, (100, 100, 400, 300), -60, 0, BAR);
    assert_eq!((x, w), (40, 460));
    assert_eq!(x + w as i32, 500);
}

#[test]
fn top_edge_stops_at_the_bar() {
    let top = Edges { left: false, top: true, right: false, bottom: false };
    let (_, y, _, h) = resize_geometry(top, (100, 100, 400, 300), 0, -500, BAR);
    assert_eq!((y, h), (BAR, 400 - BAR as u32));
}

#[test]
fn resize_never_shrinks_below_the_minimum() {
    let corner = Edges { left: true, top: true, right: false, bottom: false };
    let (x, y, w, h) = resize_geometry(corner, (100, 100, 400, 300), 1000, 1000, BAR);
    assert_eq!((w, h), (50, 50));
    assert_eq!((x + w as i32, y + h as i32), (500, 400));
}
