//! El *index*: la vista plana de un *snapshot* como mapa `ruta -> id del blob`.
//!
//! Es el formato que comparten los módulos del repositorio:
//! - [`WorkDir::snapshot`] y [`WorkDir::scan`] lo obtienen del directorio de trabajo.
//! - [`flatten_tree`] lo obtiene de un [`Tree`] ya guardado.
//! - [`crate::repo::commit::build_tree`] lo convierte de vuelta en [`Tree`].
//! - [`crate::repo::diff::diff_indexes`] compara dos de ellos.
//!
//! Las rutas siguen la convención de [`crate::workdir`]: relativas a la raíz y separadas por
//! `'/'` (ej. `"src/main.rs"`). Al ser un `BTreeMap`, siempre se recorre ordenado por ruta.
//!
//! [`WorkDir::snapshot`]: crate::workdir::WorkDir::snapshot
//! [`WorkDir::scan`]: crate::workdir::WorkDir::scan

use std::collections::BTreeMap;

use crate::{
    hash::HashStrategy,
    objects::{EntryKind, Tree},
    store::{ObjectStore, StoreError},
    workdir::join_path,
};

/// Mapa plano `ruta -> id del blob` de un *snapshot*, ordenado por ruta.
pub type Index<H> = BTreeMap<String, <H as HashStrategy>::Digest>;

/// Recorre un [`Tree`] y sus subdirectorios devolviendo su [`Index`].
pub fn flatten_tree<H: HashStrategy, S: ObjectStore>(
    store: &S,
    tree_id: &H::Digest,
) -> Result<Index<H>, StoreError> {
    let mut index = Index::<H>::new();
    collect_tree::<H, S>(store, tree_id, "", &mut index)?;
    Ok(index)
}

/// Recorrido recursivo auxiliar de [`flatten_tree`].
fn collect_tree<H: HashStrategy, S: ObjectStore>(
    store: &S,
    tree_id: &H::Digest,
    dir: &str,
    index: &mut Index<H>,
) -> Result<(), StoreError> {
    for entry in store.read::<Tree<H>>(tree_id)?.entries {
        let path = join_path(dir, &entry.name);
        match entry.kind {
            EntryKind::Blob => {
                index.insert(path, entry.hash);
            }
            EntryKind::Tree => collect_tree::<H, S>(store, &entry.hash, &path, index)?,
        }
    }
    Ok(())
}
