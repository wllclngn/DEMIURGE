// ABRAXAS's sandbox, on the thread that enters it: The state directory is
// the one place written, and the directory its config lies in, beside
// DEMIURGE's, is only read.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{symlink, OpenOptionsExt};
use std::path::Path;

use abraxas::config::Paths;
use abraxas::landlock;

#[test]
fn the_sandbox_writes_its_state_and_only_reads_beside_its_config() {
    let home = std::env::temp_dir().join(format!("abraxas-landlock-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let p = Paths::in_home(&home).unwrap();
    let config_dir = p.config_file.parent().unwrap();
    let state_dir = p.override_file.parent().unwrap();
    let settings = config_dir.join("settings.toml");
    let elsewhere = home.join("elsewhere");
    fs::write(&p.config_file, "[location]\nlatitude = 1.0\nlongitude = 2.0\n").unwrap();
    fs::write(&settings, "[[keybind]]\n").unwrap();
    fs::write(&elsewhere, "kept").unwrap();

    // As the daemon does first: The kernel lets no process with privileges
    // to gain into a sandbox of its own making.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) }, 0);
    assert!(
        landlock::install_sandbox(&state_dir.to_string_lossy(), &config_dir.to_string_lossy()),
        "no sandbox: landlock is not in this kernel"
    );

    fs::write(&p.override_file, "{}").unwrap();
    assert_eq!(fs::read_to_string(&p.override_file).unwrap(), "{}");
    fs::remove_file(&p.override_file).unwrap();
    fs::write(&p.pid_file, "1\n").unwrap();
    fs::write(&p.pid_file, "2\n").unwrap();

    assert!(fs::read_to_string(&p.config_file).unwrap().starts_with("[location]"));
    let denied = |r: std::io::Result<()>| r.unwrap_err().kind() == ErrorKind::PermissionDenied;
    assert!(denied(fs::write(&p.config_file, "")), "its own config was written");
    assert!(denied(fs::write(&settings, "")), "DEMIURGE's config was written");
    assert!(denied(fs::write(config_dir.join("new.toml"), "")), "a file was made beside the config");
    assert!(denied(fs::remove_file(&settings)), "DEMIURGE's config was removed");
    assert!(denied(symlink(&p.pid_file, config_dir.join("link"))), "a link was made beside the config");
    let emptied = |file: &Path| fs::File::options().read(true).custom_flags(libc::O_TRUNC).open(file).map(drop);
    assert!(denied(emptied(&settings)), "DEMIURGE's config was emptied");
    assert_eq!(fs::read_to_string(&settings).unwrap(), "[[keybind]]\n");
    assert_eq!(fs::read_to_string(&elsewhere).unwrap_err().kind(), ErrorKind::PermissionDenied);
}
