// What a file is, by its name: The globs of the shared MIME database, and
// the icons that stand for each type. A name is matched as the database's
// own rules have it, the weightiest glob and of those the longest, for the
// two shapes nearly every glob has: A whole name (`makefile`) and an ending
// from a dot (`*.tar.gz`). The few with other wildcards are let be.

use std::collections::HashMap;
use std::path::PathBuf;

// A glob's weight, and its type.
#[derive(Clone, Copy)]
struct Glob {
    weight: u8,
    kind: usize,
}

/// A type, and the icons that stand for it, the nearest first: Its own,
/// then the one for its kind of file.
pub struct Type {
    pub name: Box<str>,
    pub icons: [Box<str>; 2],
}

#[derive(Default)]
pub struct Types {
    // The globs that are a whole name, and those that are an ending from a
    // dot: Each first those that tell case apart, as they are written, and
    // then the others, in small letters. A glob of one kind and one of the
    // other may be written the same.
    names: [HashMap<Box<str>, Glob>; 2],
    endings: [HashMap<Box<str>, Glob>; 2],
    types: Vec<Type>,
}

impl Types {
    /// The database under each of `dirs`, the first of them the one whose
    /// word stands where two say the same with the same weight.
    pub fn load(dirs: &[PathBuf]) -> Self {
        let mut found = Self::default();
        let mut at: HashMap<Box<str>, usize> = HashMap::new();
        for dir in dirs {
            let globs = std::fs::read_to_string(dir.join("globs2")).unwrap_or_default();
            for line in globs.lines().filter(|line| !line.starts_with('#')) {
                // weight:type:glob, and :cs after a glob that tells case.
                let mut parts = line.split(':');
                let (Some(weight), Some(kind), Some(glob)) = (parts.next().and_then(|weight| weight.parse().ok()), parts.next(), parts.next()) else {
                    continue;
                };
                let cased = parts.next().is_some_and(|flags| flags.split(',').any(|flag| flag == "cs"));
                let plain = |text: &str| !text.is_empty() && !text.contains(['*', '?', '[']);
                let (shape, key) = match glob.strip_prefix('*') {
                    Some(ending) if ending.starts_with('.') && plain(ending) => (&mut found.endings, ending),
                    None if plain(glob) => (&mut found.names, glob),
                    _ => continue,
                };
                let kind = *at.entry(kind.into()).or_insert_with(|| {
                    found.types.push(Type { name: kind.into(), icons: stock(kind) });
                    found.types.len() - 1
                });
                let key: Box<str> = if cased { key.into() } else { key.to_ascii_lowercase().into() };
                let glob = Glob { weight, kind };
                shape[usize::from(!cased)].entry(key).and_modify(|held| if weight > held.weight { *held = glob }).or_insert(glob);
            }
        }
        // The icons the database names for a type in place of the stock
        // ones: Its own in `icons`, its kind's in `generic-icons`. The
        // first directory to name one stands.
        for (file, which) in [("icons", 0), ("generic-icons", 1)] {
            let mut named = vec![false; found.types.len()];
            for dir in dirs {
                let icons = std::fs::read_to_string(dir.join(file)).unwrap_or_default();
                for (kind, icon) in icons.lines().filter_map(|line| line.split_once(':')) {
                    if let Some(&kind) = at.get(kind).filter(|&&kind| !named[kind]) {
                        found.types[kind].icons[which] = icon.into();
                        named[kind] = true;
                    }
                }
            }
        }
        found
    }

    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    pub fn get(&self, kind: usize) -> &Type {
        &self.types[kind]
    }

    /// The type of a file by this name: None where no glob is the name's.
    pub fn of(&self, name: &str) -> Option<usize> {
        // The name with its ASCII letters small, as the globs that tell no
        // case are kept. No name of a file is longer than this.
        let mut small = [0u8; 255];
        let small = small.get_mut(..name.len())?;
        small.copy_from_slice(name.as_bytes());
        small.make_ascii_lowercase();
        let small = std::str::from_utf8(small).ok()?;

        let mut best: Option<(u8, usize, usize)> = None;
        let mut take = |glob: Option<&Glob>, length: usize| {
            if let Some(glob) = glob
                && best.is_none_or(|(weight, longest, _)| (glob.weight, length) > (weight, longest))
            {
                best = Some((glob.weight, length, glob.kind));
            }
        };
        take(self.names[0].get(name), name.len());
        take(self.names[1].get(small), name.len());
        for (dot, _) in name.match_indices('.') {
            take(self.endings[0].get(&name[dot..]), name.len() - dot);
            take(self.endings[1].get(&small[dot..]), name.len() - dot);
        }
        best.map(|(_, _, kind)| kind)
    }
}

// The icons a type has where the database names none for it: `text/plain`
// is `text-plain`, and its kind's is `text-x-generic`.
fn stock(kind: &str) -> [Box<str>; 2] {
    let media = kind.split('/').next().unwrap_or(kind);
    [kind.replace('/', "-").into(), format!("{media}-x-generic").into()]
}
