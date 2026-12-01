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

use std::{env, path::PathBuf};

use backends::{
    fs::FsWorkDir,
    hash::Sha1,
    mem::{MemoryRefs, MemoryStore},
};
use color_eyre::eyre::{bail, ensure};

fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;

    // La carpeta es obligatoria: retroceder y descartar borran archivos, así que no se asume
    // la carpeta actual
    let Some(root) = env::args_os().nth(1).map(PathBuf::from) else {
        bail!("uso: gust <carpeta>");
    };
    ensure!(root.is_dir(), "no es una carpeta: {}", root.display());

    // Los objetos y las referencias siguen en memoria: el historial se pierde al salir
    let mut store = MemoryStore::default();
    let mut refs = MemoryRefs::<Sha1>::new("main");
    let mut workdir = FsWorkDir::new(root);

    gui::run::<Sha1, _, _, _>(&mut store, &mut refs, &mut workdir)?;
    Ok(())
}
