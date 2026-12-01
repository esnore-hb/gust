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
mod repo;
mod index;
mod objects;
mod backends;

use std::{env, path::PathBuf};

use backends::{
    fs::{FsRefs, FsStore, FsWorkDir, Layout},
    hash::Sha1,
};
use color_eyre::eyre::eyre;
use hash::Hex;
use workdir::WorkDirMut;

fn main() -> color_eyre::Result<()> {
    color_eyre::install()?;

    // La carpeta es obligatoria: retroceder y descartar borran archivos, así que no se asume
    // la carpeta actual
    let Some(root) = env::args_os().nth(1).map(PathBuf::from) else {
        bail!("uso: gust <carpeta>");
    };
    ensure!(root.is_dir(), "no es una carpeta: {}", root.display());

    // El repositorio vive en `<carpeta>/.gust`: se crea solo la primera vez
    let layout = Layout::new(&root);
    if !layout.gust_dir().is_dir() {
        layout.init("main")?;
    }
    let mut store = FsStore::new(layout.clone());
    let mut refs = FsRefs::<Sha1>::new(layout);
    let mut workdir = FsWorkDir::new(root);

    gui::run::<Sha1, _, _, _>(&mut store, &mut refs, &mut workdir)?;
    Ok(())
}
