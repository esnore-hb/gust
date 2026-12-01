mod backends;
mod commit;
mod demo;
mod gui;
mod hash;
mod log;
mod objects;
mod refs;
mod store;
mod workdir;

use backends::{
    hash::Sha1,
    mem::{MemoryRefs, MemoryStore, MemoryWorkDir},
};
use workdir::WorkDirMut;

fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;

    let mut store = MemoryStore::default();
    let mut refs = MemoryRefs::<Sha1>::new("main");
    let mut workdir = MemoryWorkDir::default();
    workdir.write_file("README.md", b"# gust\n")?;

    gui::run::<Sha1, _, _, _>(&mut store, &mut refs, &mut workdir)?;
    Ok(())
}
