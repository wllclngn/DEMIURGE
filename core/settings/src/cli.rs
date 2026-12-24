// DEMIURGE Settings' command line:
//   demiurge-settings            the user's three files
//   demiurge-settings -c <path>  <path> in place of settings.toml, as the
//                                compositor was given it
//   demiurge-settings -V         version
//   demiurge-settings -h         help

use std::path::PathBuf;
use std::process::ExitCode;

/// The path given in place of the user's settings.toml, or the code to exit
/// with at once.
pub fn parse() -> Result<Option<PathBuf>, ExitCode> {
    let mut args = std::env::args_os().skip(1);
    let mut config = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-c" | "--config") => match args.next() {
                Some(path) => config = Some(std::path::absolute(&path).unwrap_or_else(|_| path.into())),
                None => return Err(wrong("-c takes a path")),
            },
            Some("-V" | "--version") => {
                println!("demiurge-settings {}", env!("CARGO_PKG_VERSION"));
                return Err(ExitCode::SUCCESS);
            }
            Some("-h" | "--help") => {
                print_help();
                return Err(ExitCode::SUCCESS);
            }
            _ => return Err(wrong(&format!("unknown argument '{}'", arg.to_string_lossy()))),
        }
    }
    Ok(config)
}

/// The exit code for how the run ended.
pub fn report(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[settings] {}", e);
            ExitCode::FAILURE
        }
    }
}

fn wrong(what: &str) -> ExitCode {
    eprintln!("[settings] {}; -h for help", what);
    ExitCode::from(2)
}

fn print_help() {
    println!(
        "DEMIURGE Settings: Every key of settings.toml, cherrypie.toml and abraxas.toml\n\
         \n\
         usage: demiurge-settings [-c path] [-h] [-V]\n\
         \n\
         Up/Down PgUp/PgDn Home/End  move the cursor\n\
         what a name begins with     to the first name that begins so\n\
         Return                      change the row's value, or open its page\n\
         Space                       turn a toggle\n\
         F2                          type over a value\n\
         Delete                      unset a key; take an entry out, once asked\n\
         Ctrl+Shift+N                a new entry after the cursor's\n\
         Ctrl+Shift+Up/Down          move an entry\n\
         Backspace, Alt+Left/Right   back / back / forward\n\
         Alt+Up                      to the list an entry is in\n\
         Tab                         to the tables at the side, and back\n\
         Ctrl+F or F3                search\n\
         Shift+F10 or Menu           the menu of the cursor's row\n\
         F5 or Ctrl+R                read the files again, what is not saved let go\n\
         Ctrl+W                      close\n\
         \n\
         A change is in its file at once, its comments and its order kept. One\n\
         the file's program would refuse is kept here until it would not. -c\n\
         names another file in place of ~/.config/demiurge/settings.toml."
    );
}
