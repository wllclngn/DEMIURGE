// For the tests that draw: A drawing kept as a PNG, for a look at it, when
// DEMIURGE_RENDERS names the directory to keep it in.

pub fn keep(surface: &cairo::ImageSurface, name: &str) {
    if let Some(dir) = std::env::var_os("DEMIURGE_RENDERS") {
        let path = std::path::Path::new(&dir).join(name);
        demiurge_core::torrentius::surface_to_png(surface, &path).expect("the render kept");
    }
}
