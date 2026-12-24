// What a part of a window draws on black, by its pixels.

use demiurge_core::torrentius::new_surface;

pub struct Drawn {
    stride: i32,
    data: Vec<u8>,
}

impl Drawn {
    pub fn on_black(w: i32, h: i32, draw: impl FnOnce(&cairo::Context)) -> Self {
        let (mut surface, cr) = new_surface(w, h).expect("a surface");
        draw(&cr);
        drop(cr);
        let stride = surface.stride();
        let data = surface.data().expect("its pixels").to_vec();
        Self { stride, data }
    }

    /// Red, green and blue.
    pub fn at(&self, x: i32, y: i32) -> [u8; 3] {
        let at = (y * self.stride + x * 4) as usize;
        [self.data[at + 2], self.data[at + 1], self.data[at]]
    }

    /// The first column and the last, the first row and the last, of what is
    /// `is` in a part of the drawing: None where nothing there is.
    pub fn bounds(&self, x: std::ops::Range<i32>, y: std::ops::Range<i32>, is: impl Fn([u8; 3]) -> bool) -> Option<[i32; 4]> {
        let found: Vec<(i32, i32)> = y.flat_map(|y| x.clone().map(move |x| (x, y))).filter(|&(x, y)| is(self.at(x, y))).collect();
        let (xs, ys) = (|| found.iter().map(|at| at.0), || found.iter().map(|at| at.1));
        Some([xs().min()?, xs().max()?, ys().min()?, ys().max()?])
    }
}
