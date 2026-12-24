// GNOSIS's command line:
//   gnosis [path]   open at <path>, a file's shown in its folder (default:
//                   $HOME, or cwd if HOME unset)
//   gnosis -h       help

use std::path::PathBuf;
use std::process::ExitCode;

use demiurge_core::config::{self, Config};

/// The config and the path to open at, or the code to exit with at once
/// (after the help).
pub fn parse() -> Result<(Config, PathBuf), ExitCode> {
    let mut start: Option<PathBuf> = None;
    for a in std::env::args_os().skip(1) {
        match a.to_str() {
            Some("-h" | "--help") => {
                print_help();
                return Err(ExitCode::SUCCESS);
            }
            _ => start = Some(PathBuf::from(a)),
        }
    }
    // From the top, so that the folder a path given is in has a name too.
    let start = start.map_or_else(default_dir, |path| std::path::absolute(&path).unwrap_or(path));
    let cfg = config::Paths::init()
        .and_then(|p| config::load(&p))
        .unwrap_or_default();
    Ok((cfg, start))
}

/// The exit code for how GNOSIS's run ended.
pub fn report(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[gnosis] {}", e);
            ExitCode::FAILURE
        }
    }
}

fn default_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")))
}

fn print_help() {
    println!(
        "GNOSIS -- DEMIURGE file manager\n\
         \n\
         usage: gnosis [path] [-h]\n\
         \n\
         Up/Down PgUp/PgDn Home/End  move the cursor and select its row; with\n\
         \x20                           Shift through it, with Ctrl the cursor alone\n\
         Ctrl+Space                  the cursor's row in or out of what is selected\n\
         what a name begins with     to the first name that begins so\n\
         Enter                       into a folder; an archive is extracted beside\n\
         \x20                           itself, any other file goes to the opener\n\
         Backspace / Alt+Left/Right  back / back / forward\n\
         Alt+Up                      to the parent\n\
         Ctrl+L, Alt+D or F4         type a path in the address\n\
         Ctrl+F, Ctrl+E or F3        search\n\
         Ctrl+A / Escape             select every row / none\n\
         Ctrl+C / Ctrl+X / Ctrl+V    copy / cut / paste files\n\
         Delete / Shift+Delete       to the trash / removed for good, once asked\n\
         F2 / Ctrl+Shift+N           rename / a new folder\n\
         Shift+F10 or Menu           the menu of the cursor's row\n\
         Escape, nothing selected    stop the job running\n\
         Ctrl+H                      show or hide dotfiles\n\
         F5 or Ctrl+R                read the folder again\n\
         Ctrl+W                      close\n\
         \n\
         A press selects a row, a second opens it, and the right button\n\
         hangs a menu, an archive's with Extract in it. Opened at a file,\n\
         GNOSIS shows its folder with the file selected. [gnosis] in the\n\
         config: show_hidden, opener, places, columns."
    );
}
