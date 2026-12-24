// Torrentius's drawing primitives: Colors read from their hex, the font
// options every surface draws with, and a surface of the size asked for.

use demiurge_core::torrentius::{PanelColors, PanelRow, draw_panel, make_font_options, new_surface, parse_hex};

// A color is its six digits in either case, with a # or without one, and
// what is no color is black, whatever letters it is written in.
#[test]
fn a_color_is_read_from_its_hex() {
    for (hex, channels) in [
        ("#000000", [0, 0, 0]),
        ("#ffffff", [255, 255, 255]),
        ("#4A4881", [0x4A, 0x48, 0x81]),
        ("ff0000", [255, 0, 0]),
        ("#FF8800", [255, 0x88, 0]),
        ("#abc", [0, 0, 0]),
        ("#ff88zz", [0, 0, 0]),
        ("#fé8800", [0, 0, 0]),
        ("#ff880é", [0, 0, 0]),
    ] {
        assert_eq!(<[f64; 3]>::from(parse_hex(hex)), channels.map(|c: u8| f64::from(c) / 255.0), "{hex}");
    }
}

#[test]
fn font_options_have_subpixel_rgb_slight_on() {
    let opts = make_font_options().expect("font options should construct");
    assert_eq!(opts.antialias(), cairo::Antialias::Subpixel);
    assert_eq!(opts.subpixel_order(), cairo::SubpixelOrder::Rgb);
    assert_eq!(opts.hint_style(), cairo::HintStyle::Slight);
    assert_eq!(opts.hint_metrics(), cairo::HintMetrics::On);
}

#[test]
fn new_surface_yields_rgb24_surface_at_requested_size() {
    let (surface, _cr) = new_surface(400, 30).expect("surface should allocate");
    assert_eq!(surface.format(), cairo::Format::Rgb24);
    assert_eq!(surface.width(), 400);
    assert_eq!(surface.height(), 30);
}

// A panel's value ends at its right, and one too long for the room beside its
// label is cut short: A long password's dots and PAM's longer sentences were
// drawn over the label, and out of the panel.
#[test]
fn a_panels_value_stays_in_its_row() {
    let (black, white) = ((0.0, 0.0, 0.0), (1.0, 1.0, 1.0));
    let colors = PanelColors { bg: black, fg: white, accent: black, border: black };
    // The columns something is drawn in, by a panel 300 wide set 30 in.
    let columns = |value: &str| -> Vec<usize> {
        let (mut surface, cr) = new_surface(360, 60).unwrap();
        let layout = pangocairo::functions::create_layout(&cr);
        layout.set_font_description(Some(&pango::FontDescription::from_string("monospace 12")));
        draw_panel(&cr, &layout, 30.0, 10.0, 300.0, 40.0, "", &[PanelRow { label: "STATUS", value }], &colors);
        drop((layout, cr));
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        (0..360).filter(|x| (0..60).any(|y| data[y * stride + x * 4..][..3] != [0, 0, 0])).collect()
    };
    let label = columns("");
    let end = *label.last().expect("a label is drawn");
    for value in ["x", &"x".repeat(60), &"\u{25cf}".repeat(200)] {
        let (beside, own): (Vec<usize>, Vec<usize>) = columns(value).into_iter().partition(|&x| x <= end + 4);
        assert_eq!(beside, label, "{value:?} is drawn over its label");
        assert!(own.last().is_some_and(|x| (290..314).contains(x)), "{value:?} does not end at the panel's right: {own:?}");
    }
}
