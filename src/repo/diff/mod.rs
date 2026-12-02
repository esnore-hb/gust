//! Calcula diferencias entre *snapshots* del repositorio: dos [`Index`], dos [`Tree`],
//! dos [`Commit`] o `HEAD` contra el directorio de trabajo ([`WorkDir`]).
//!
//! Es genérico sobre el algoritmo de hash ([`HashStrategy`]), el almacenamiento de objetos
//! ([`ObjectStore`]), las referencias ([`RefStore`]) y el directorio de trabajo ([`WorkDir`]),
//! por lo que no depende de ningún *backend* concreto.
//!
//! ## Organización
//! | Módulo    | Contenido                                                                 |
//! |-----------|---------------------------------------------------------------------------|
//! | (este)    | *Diffs* que leen del repositorio: *trees*, *commits* y `HEAD` contra el directorio de trabajo |
//! | `changes` | Modelo de un cambio ([`DiffEntry`], [`ChangeKind`]) y [`diff_indexes`]     |
//! | `lines`   | Comparación de contenido línea a línea ([`DiffStrategy`], [`is_binary`])  |
//!
//! Los submódulos son privados: todo se re-exporta desde aquí. Obtener un [`Index`] es tarea
//! de [`crate::index`] y [`crate::workdir`]; este módulo solo los compara.
//!
//! ## Limitaciones conocidas (post-MVP)
//! - **Aplanado completo:** [`diff_trees`] solo se salta el trabajo si los dos *trees* raíz son
//!   idénticos; si no, aplana ambos enteros, aunque compartan subdirectorios iguales.
//!
//! [`Tree`]: crate::objects::Tree
//! [`WorkDir`]: crate::workdir::WorkDir
//! [`ObjectStore`]: crate::store::ObjectStore
//! [`RefStore`]: crate::refs::RefStore

mod changes;
mod lines;

use std::{error::Error, fmt};

pub use changes::{ChangeKind, Changes, DiffEntry, diff_indexes};
pub use lines::{DiffStrategy, Line, is_binary};

use crate::{
    hash::HashStrategy,
    index::{Index, flatten_tree},
    objects::Commit,
    refs::{RefError, RefStore},
    repo::commit::root_tree,
    store::{ObjectStore, StoreError},
    workdir::{WorkDir, WorkDirError},
};

/// # DiffError
/// Error producido al calcular diferencias que involucran referencias o el directorio de trabajo.
///
/// Es transparente: muestra el mensaje del error que envuelve y delega en él su `source`.
#[derive(Debug)]
#[non_exhaustive]
pub enum DiffError {
    /// Error al leer objetos del almacenamiento
    Store(StoreError),
    /// Error al consultar referencias (`HEAD`)
    Ref(RefError),
    /// Error al recorrer o leer el directorio de trabajo
    WorkDir(WorkDirError),
}

impl DiffError {
    /// Devuelve el error concreto que envuelve esta variante.
    fn inner(&self) -> &(dyn Error + 'static) {
        match self {
            Self::Store(err) => err,
            Self::Ref(err) => err,
            Self::WorkDir(err) => err,
        }
    }
}

impl fmt::Display for DiffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.inner(), f)
    }
}

impl Error for DiffError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        // Como el mensaje ya es el del error envuelto, devolverlo aquí lo imprimiría dos veces
        self.inner().source()
    }
}

impl From<StoreError> for DiffError {
    fn from(err: StoreError) -> Self {
        Self::Store(err)
    }
}

impl From<RefError> for DiffError {
    fn from(err: RefError) -> Self {
        Self::Ref(err)
    }
}

impl From<WorkDirError> for DiffError {
    fn from(err: WorkDirError) -> Self {
        Self::WorkDir(err)
    }
}

/// Como [`flatten_tree`], pero un `None` produce un índice vacío (ej. el padre de un *commit*
/// raíz o una rama sin *commits*).
fn tree_index<H: HashStrategy, S: ObjectStore>(
    store: &S,
    tree_id: Option<&H::Digest>,
) -> Result<Index<H>, StoreError> {
    match tree_id {
        Some(id) => flatten_tree::<H, S>(store, id),
        None => Ok(Index::<H>::new()),
    }
}

/// Compara dos [`Tree`](crate::objects::Tree) (un `None` equivale a un árbol vacío, útil para
/// el primer *commit*).
pub fn diff_trees<H: HashStrategy, S: ObjectStore>(
    store: &S,
    old: Option<&H::Digest>,
    new: Option<&H::Digest>,
) -> Result<Changes<H::Digest>, StoreError> {
    if old == new {
        return Ok(Vec::new());
    }
    let old_index = tree_index::<H, S>(store, old)?;
    let new_index = tree_index::<H, S>(store, new)?;
    Ok(diff_indexes::<H>(&old_index, &new_index).collect())
}

/// Compara dos [`Commit`]; con `old = None` muestra todos los archivos de `new` como agregados.
///
/// Para ver un *commit* contra su padre (`show`), [`show_commit`] evita leerlo dos veces.
///
/// ## Ejemplo
/// ```ignore
/// // Cambios entre dos commits cualesquiera
/// let changes = diff_commits::<Sha1, _>(&store, Some(&older_id), &newer_id)?;
/// ```
pub fn diff_commits<H: HashStrategy, S: ObjectStore>(
    store: &S,
    old: Option<&H::Digest>,
    new: &H::Digest,
) -> Result<Changes<H::Digest>, StoreError> {
    if old == Some(new) {
        return Ok(Vec::new());
    }
    let old_tree = root_tree::<H, S>(store, old)?;
    let new_tree = root_tree::<H, S>(store, Some(new))?;
    diff_trees::<H, S>(store, old_tree.as_ref(), new_tree.as_ref())
}

/// Lee el *commit* `id` y lo compara con su primer padre: la base de `show`.
///
/// Devuelve también el [`Commit`] para mostrar su mensaje y metadatos sin volver a leerlo. En
/// un *commit* raíz, todos sus archivos aparecen como agregados.
///
/// ## Ejemplo
/// ```ignore
/// let (commit, changes) = show_commit::<Sha1, _>(&store, &commit_id)?;
/// println!("{}", commit.message);
/// ```
pub fn show_commit<H: HashStrategy, S: ObjectStore>(
    store: &S,
    id: &H::Digest,
) -> Result<(Commit<H>, Changes<H::Digest>), StoreError> {
    let commit = store.read::<Commit<H>>(id)?;
    let parent_tree = root_tree::<H, S>(store, commit.parents.first())?;
    let changes = diff_trees::<H, S>(store, parent_tree.as_ref(), Some(&commit.root_hash))?;
    Ok((commit, changes))
}

/// Compara el último *commit* en `HEAD` (o un árbol vacío si aún no hay *commits*) contra el
/// estado actual del directorio de trabajo, sin escribir objetos en `store`.
pub fn diff_workdir<H, S, R, W>(
    store: &S,
    refs: &R,
    workdir: &W,
) -> Result<Changes<H::Digest>, DiffError>
where
    H: HashStrategy,
    S: ObjectStore,
    R: RefStore<H>,
    W: WorkDir,
{
    let head_tree = root_tree::<H, S>(store, refs.resolve_head()?.as_ref())?;
    let head_index = tree_index::<H, S>(store, head_tree.as_ref())?;
    let wd_index = workdir.scan::<H>()?;
    Ok(diff_indexes::<H>(&head_index, &wd_index).collect())
}
