// wlr-gamma-control, as ABRAXAS speaks it: One control an output, given its
// ramps' size and taking a ramp where the output's CRTC has a gamma table,
// and refused where it has none. Xvfb and virtio-gpu have none; the desktop's
// stage also runs this on a card that has one, and says so by
// DEMIURGE_TEST_GAMMA.

mod common;

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsFd, FromRawFd};

use common::Demiurge;
use common::client::Client;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1;
use wayland_protocols_wlr::gamma_control::v1::client::zwlr_gamma_control_v1::Event;

// A linear ramp for each channel, `size` entries, in a sealed memfd.
fn linear_ramps(size: u32) -> File {
    let fd = unsafe { libc::memfd_create(c"gamma-test".as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) };
    assert!(fd >= 0, "memfd_create: {}", std::io::Error::last_os_error());
    let mut file = unsafe { File::from_raw_fd(fd) };
    let ramp: Vec<u8> = (0..size).flat_map(|i| ((i * 0xFFFF / (size - 1)) as u16).to_ne_bytes()).collect();
    file.write_all(&ramp.repeat(3)).expect("write the ramps");
    unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE) };
    file
}

#[test]
fn a_gamma_control_answers_as_its_outputs_crtc_allows() {
    let demiurge = Demiurge::new();
    let mut client = Client::of(&demiurge);
    let manager: ZwlrGammaControlManagerV1 = client.bind(1..=1);
    let output: WlOutput = client.bind(1..=4);
    // The size of the ramps the `n`th control takes; none where it is
    // refused.
    let answer = |client: &mut Client, n: usize| {
        client.hears("a gamma control's answer", n, |event| match event {
            Event::GammaSize { size } => Some(Some(*size)),
            Event::Failed => Some(None),
            _ => None,
        })
    };

    let first = manager.get_gamma_control(&output, &client.qh, 1);
    let Some(size) = answer(&mut client, 1) else {
        assert!(std::env::var_os("DEMIURGE_TEST_GAMMA").is_none(), "a control is refused on a card with a gamma table");
        return;
    };
    assert!(size > 1, "a gamma table of {size} entries");
    first.set_gamma(linear_ramps(size).as_fd());
    client.roundtrip();
    assert_eq!(answer(&mut client, 1), Some(size), "a linear ramp was refused");

    manager.get_gamma_control(&output, &client.qh, 2);
    assert_eq!(answer(&mut client, 2), None, "a second control was given an output the first holds");
    first.destroy();
    manager.get_gamma_control(&output, &client.qh, 3);
    assert_eq!(answer(&mut client, 3), Some(size), "an output its control let go was refused");
}
