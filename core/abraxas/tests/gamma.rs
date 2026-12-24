// The color of a temperature, by the blackbody table's own entries, and the
// ramps it is put on a monitor as.

use abraxas::gamma::colorramp::{fill_gamma_ramps, temp_to_rgb};

// The table's first entry, its last two and its white, one more, and a
// temperature three quarters of the way from that one to the next.
#[test]
fn a_temperature_has_its_color_and_one_between_two_a_color_between_theirs() {
    for (kelvin, color) in [
        (1000, [1.0, 0.18172716, 0.0]),
        (2900, [1.0, 0.70602449, 0.40267128]),
        (2975, [1.0, 0.71633326, 0.42211896]),
        (6500, [1.0, 1.0, 1.0]),
        (24900, [0.62808356, 0.75331217, 1.0]),
        (25000, [0.62774186, 0.75306977, 1.0]),
    ] {
        let rgb = temp_to_rgb(kelvin).unwrap();
        let far = [rgb.r, rgb.g, rgb.b].into_iter().zip(color).map(|(is, wanted): (f32, f32)| (is - wanted).abs()).fold(0.0, f32::max);
        assert!(far < 1e-6, "{kelvin}K is {}, {}, {}", rgb.r, rgb.g, rgb.b);
    }
    assert!(temp_to_rgb(999).is_err() && temp_to_rgb(25001).is_err(), "a color beyond the table's ends");
}

// Each ramp rises evenly from nothing to its part of the color, dimmed by the
// brightness, which is no less than none and no more than all.
#[test]
fn a_ramp_rises_evenly_to_its_color() {
    let ramps = |size: usize, brightness: f32| {
        let mut ramps = [vec![7u16; size], vec![7u16; size], vec![7u16; size]];
        let [r, g, b] = &mut ramps;
        fill_gamma_ramps(2800, size, r, g, b, brightness).map(|()| ramps).ok()
    };
    let six = [[0, 13107, 26214, 39321, 52428, 65535], [0, 9064, 18129, 27194, 36259, 45324], [0, 4925, 9851, 14776, 19702, 24627]];
    assert_eq!(ramps(6, 1.0).unwrap(), six);
    assert_eq!(ramps(6, 2.0).unwrap(), six);
    assert_eq!(ramps(2, 0.5).unwrap(), [[0, 32767], [0, 22662], [0, 12313]]);
    assert_eq!(ramps(2, -1.0).unwrap(), [[0, 0]; 3]);
    assert!(ramps(1, 1.0).is_none(), "a ramp of one entry rises to nothing");
}
