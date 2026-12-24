// What the tests share: A change told by a path's text, and the three files
// in a directory of their own.

#![allow(dead_code)]

use std::fs;
use std::path::PathBuf;

use demiurge_core::config::Paths;
use settings::doc::{Change, Step};
use settings::files::{Files, Snapshot};
use settings::schema::File;
use toml::Value;

// A path as `keybind.0.key`.
pub fn at(path: &'static str) -> Vec<Step> {
    path.split('.').map(|part| part.parse().map_or(Step::Key(part), Step::At)).collect()
}

pub fn value(text: &str) -> Value {
    format!("v = {text}").parse::<toml::Table>().expect(text).remove("v").unwrap()
}

pub fn set(path: &'static str, to: &str) -> Change {
    Change::Set(at(path), value(to))
}

pub fn insert(path: &'static str, nth: usize, what: &str) -> Change {
    Change::Insert(at(path), nth, value(what))
}

pub fn remove(path: &'static str) -> Change {
    Change::Remove(at(path))
}

pub fn to(path: &'static str, nth: usize) -> Change {
    Change::Move(at(path), nth)
}

pub struct Desk {
    pub dir: tempfile::TempDir,
    pub files: Files,
    pub shown: Snapshot,
}

impl Desk {
    // The three files with these texts, and none where there is none.
    pub fn of(texts: [Option<&str>; 3]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in File::ALL.into_iter().zip(texts) {
            if let Some(text) = text {
                fs::write(dir.path().join(file.name()), text).unwrap();
            }
        }
        let path = |file: File| dir.path().join(file.name());
        let mut files = Files::new(Paths::with_config(path(File::Settings)), path(File::Cherrypie), path(File::Abraxas));
        let shown = files.snapshot();
        Self { dir, files, shown }
    }

    pub fn settings(text: &str) -> Self {
        Self::of([Some(text), None, None])
    }

    pub fn path(&self, file: File) -> PathBuf {
        self.dir.path().join(file.name())
    }

    // What is on the disk.
    pub fn text(&self, file: File) -> String {
        fs::read_to_string(self.path(file)).unwrap()
    }

    // A change asked of the files as they are shown.
    pub fn ask(&mut self, file: File, change: Change) {
        self.files.change(file, change, self.shown.seq);
        self.shown = self.files.snapshot();
    }

    // A file written by another program, and read again.
    pub fn elsewhere(&mut self, file: File, text: &str) {
        fs::write(self.path(file), text).unwrap();
        assert!(self.files.reread(), "{} is as it was", file.name());
        self.shown = self.files.snapshot();
    }

    // Why a file is not saved, as it is shown.
    pub fn unsaved(&self, file: File) -> Option<&str> {
        self.shown.file(file).unsaved.as_deref()
    }

    // What stands at a path, as TOML has it, and whether the file says it.
    pub fn shows(&self, file: File, path: &'static str) -> Option<(String, bool)> {
        self.shown.file(file).at(&at(path)).map(|(value, set)| (value.to_string(), set))
    }
}
