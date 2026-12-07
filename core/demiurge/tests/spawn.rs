// Which spawn commands need a shell: Pipes, redirects, variables, globs and
// tildes do; plain argument lists run directly. And where a command is
// looked for: Down the PATH its child is given, where posix_spawnp alone
// searches the caller's.

use demiurge_core::spawn::{self, needs_shell};

// A directory of its own holding `name`, a link to `program`.
fn dir_holding(name: &str, program: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("demiurge-spawn-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(program, dir.join(name)).unwrap();
    dir
}

// Wait for `pid`, a child started here; its exit status.
fn exit_status(pid: libc::pid_t) -> i32 {
    let mut status = 0;
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid, "no such child");
    assert!(libc::WIFEXITED(status), "the child did not exit: {status}");
    libc::WEXITSTATUS(status)
}

// The compositor puts its own directory first in the PATH it hands what it
// starts: The lock it starts by name is that directory's, not one further
// down the compositor's own PATH, and not missing where none is.
#[test]
fn a_command_is_found_down_the_path_its_child_is_given() {
    let dir = dir_holding("demiurge-spawn-probe", "/usr/bin/true");
    assert_eq!(spawn::spawn_with("demiurge-spawn-probe", &[]), None, "found with no PATH naming its directory");

    let path = dir.to_string_lossy().into_owned();
    let pid = spawn::spawn_with("demiurge-spawn-probe", &[("PATH", path)]).expect("not found in the PATH given");
    assert_eq!(exit_status(pid), 0, "the command found did not run");
    let _ = std::fs::remove_dir_all(dir);
}

// The first directory holding it wins, as down any PATH.
#[test]
fn the_first_directory_down_the_path_given_wins() {
    let first = dir_holding("true", "/usr/bin/false");
    let path = format!("{}:/usr/bin", first.display());
    let pid = spawn::spawn_with("true", &[("PATH", path)]).expect("not found");
    assert_eq!(exit_status(pid), 1, "/usr/bin's ran, not the first directory's");
    let _ = std::fs::remove_dir_all(first);
}

// A command the caller's own PATH holds is not started when the PATH given
// does not: The child's PATH is the one searched, not one more.
#[test]
fn a_command_outside_the_path_given_is_not_started() {
    let elsewhere = dir_holding("demiurge-spawn-other", "/usr/bin/true");
    let path = elsewhere.to_string_lossy().into_owned();
    assert_eq!(spawn::spawn_with("true", &[("PATH", path)]), None);
    let _ = std::fs::remove_dir_all(elsewhere);
}

#[test]
fn simple_command_direct() {
    assert!(!needs_shell("kitty"));
    assert!(!needs_shell("physlock"));
}

#[test]
fn multi_arg_no_metachars_direct() {
    assert!(!needs_shell("brightnessctl set 5%+"));
    assert!(!needs_shell("brightnessctl set 5%-"));
    assert!(!needs_shell("wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+"));
    assert!(!needs_shell("wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle"));
}

#[test]
fn dollar_var_needs_shell() {
    assert!(needs_shell("flameshot gui -p $HOME"));
    assert!(needs_shell("flameshot full -p $HOME"));
}

#[test]
fn pipe_needs_shell() {
    assert!(needs_shell("echo hello | grep o"));
}

#[test]
fn redirect_needs_shell() {
    assert!(needs_shell("echo hi > /tmp/out"));
}

#[test]
fn tilde_needs_shell() {
    assert!(needs_shell("kitty -d ~"));
}

#[test]
fn glob_needs_shell() {
    assert!(needs_shell("rm /tmp/foo*"));
}

#[test]
fn semicolon_needs_shell() {
    assert!(needs_shell("a ; b"));
}

// A child holds the descriptor it is started with, under its own number,
// and no other of the parent's: A connection made for one child reaches
// that child alone.
#[test]
fn a_child_holds_the_descriptor_it_is_started_with_and_no_other() {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    let (mut ours, theirs) = std::os::unix::net::UnixStream::pair().expect("a socket pair");
    let fd = theirs.as_raw_fd();

    let pid = spawn::spawn_with(&format!("echo plain >&{fd}"), &[]).expect("the child starts");
    assert_ne!(exit_status(pid), 0, "a child wrote to a descriptor it was not started with");

    let pid = spawn::spawn_holding(&format!("echo held >&{fd}"), &[], fd).expect("the child starts");
    assert_eq!(exit_status(pid), 0, "the child could not write to the descriptor it was started with");
    drop(theirs);
    let mut said = String::new();
    ours.read_to_string(&mut said).expect("what the children wrote");
    assert_eq!(said, "held\n");
}
