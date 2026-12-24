// GNOSIS -- file manager for DEMIURGE. Replaces pcmanfm.
//
// Named for gnostic knowledge -- the desktop's organ of seeing-into:
// it lets you *know* your filesystem. Pairs with demiurge (the
// craftsman) and abraxas (the gnostic deity) so the suite's naming
// coheres.
//
// Concurrent, atomic and event driven: A back that takes requests and
// publishes whole snapshots, and over it a view that turns each key and
// press into a request and draws from the snapshot it holds. The binary,
// crates/gnosis/, shows it in an xdg toplevel, drawn with Cairo +
// Pango, the same torrentius vocabulary as the bar / lock / MEDUSA; no
// GTK, no Qt. Explorer's keys, and the mouse throughout. Nothing polls:
// Idle is zero work.
//
// Module layout:
//   back        -- the one owner of what a window shows: Requests in,
//                  snapshots out, on a thread that never waits on a disk
//   listing     -- a folder's entries, their order, the filter and the
//                  selection
//   scan        -- a folder read from the disk, names first
//   keys        -- the keys names are searched and ordered by
//   latin       -- the Latin letters and the marks they carry, as Unicode's
//                  root collation orders them
//   places      -- the folders a sidebar lists
//   drives      -- udisks2 drives for the sidebar, mounted off the window's
//                  thread
//   mime        -- what a file is by its name, off the shared MIME database
//   icons       -- the icon theme's icons, found as its specification has it
//                  and drawn on a thread of their own
//   svg         -- an SVG drawn by the system's librsvg
//   thumbs      -- freedesktop image thumbnails, and the pictures of them
//                  the view draws
//   ops         -- copies, moves, the trash, deletion and extraction, each
//                  landing whole or not at all
//   archive     -- an archive unpacked into a folder, read by the system's
//                  libarchive and written here
//   fs          -- the trash, renames, new folders and file URIs
//   clip        -- files on the system's clipboard, offered and read
//   sublimation -- the sort and search core's C interface
//   view        -- the window's contents, drawn from a snapshot, and the
//                  request each key and press is
//   cli         -- the command line

pub mod archive;
pub mod back;
pub mod cli;
pub mod clip;
pub mod drives;
pub mod fs;
pub mod icons;
pub mod keys;
pub mod listing;
pub mod mime;
pub mod ops;
pub mod places;
pub mod scan;
pub mod sublimation;
pub mod svg;
pub mod thumbs;
pub mod view;
mod latin;
