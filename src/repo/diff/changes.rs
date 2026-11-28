//! Modelo de un cambio ([`ChangeKind`], [`DiffEntry`]) y [`diff_indexes`], que los produce
//! comparando dos [`Index`] sin leer nada del repositorio.
//!
//! Es la única parte de [`super`] que usa un crate externo: `itertools`, para recorrer dos
//! [`Index`] a la vez.

use itertools::{
    EitherOrBoth::{Both, Left, Right},
    Itertools,
};

use crate::{hash::HashStrategy, index::Index};

/// # ChangeKind
/// Tipo de cambio detectado en un archivo entre dos *snapshots*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeKind<D> {
    /// El archivo no existía en el origen y apareció en el destino
    Added { new: D },
    /// El archivo existía en el origen y dejó de existir en el destino
    Removed { old: D },
    /// El archivo existe en ambos *snapshots*, pero cambió su contenido
    Modified { old: D, new: D },
}

/// # DiffEntry
/// Representa el cambio de un archivo concreto dentro del resultado de un *diff*.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffEntry<D> {
    /// Ruta relativa al repositorio (ej. `"src/main.rs"`)
    pub path: String,
    /// Tipo de cambio y *digests* de los *blobs* involucrados
    pub kind: ChangeKind<D>,
}

/// Resultado de un *diff*: un [`DiffEntry`] por archivo cambiado, ordenados por ruta.
pub type Changes<D> = Vec<DiffEntry<D>>;

/// Compara dos [`Index`] y devuelve un iterador sobre los cambios, en orden de ruta.
///
/// Cada `next()` entrega un [`DiffEntry`] con la ruta y el tipo de cambio:
/// - [`ChangeKind::Added`]: Si la ruta se encuentra en el índice `new` y no en `old`. Devuelve el hash en `new`
/// - [`ChangeKind::Removed`]: Si la ruta se encuentra `old` y no en `new`. Devuelve el hash en `old`
/// - [`ChangeKind::Modified`]: Si ambas rutas existen y el hash es distinto. Devuelve ambos hash.
///
/// Las rutas que están en ambos índices con el mismo blob no aparecen en el iterador.
///
/// Depende de que [`Index`] sea un `BTreeMap`: ambos lados se recorren ordenados por ruta y sin rutas repetidas,
/// así cada ruta se empareja con la suya.
///
/// ## Ejemplo
/// ```ignore
/// // Todos los cambios en un Vec
/// let changes: Changes<_> = diff_indexes::<HashKetchum>(&head, &workdir).collect();
///
/// // Solo saber si hay alguno, sin recorrer el resto
/// let dirty = diff_indexes::<HashKetchum>(&head, &workdir).next().is_some();
/// ```
pub fn diff_indexes<'a, H: HashStrategy>(
    old: &'a Index<H>,
    new: &'a Index<H>,
) -> impl Iterator<Item = DiffEntry<H::Digest>> + 'a {
    old.iter()
        .merge_join_by(new, |(old_path, _), (new_path, _)| old_path.cmp(new_path))
        .filter_map(|pair| {
            let (path, kind) = match pair {
                Left((path, id)) => (path, ChangeKind::Removed { old: id.clone() }),
                Right((path, id)) => (path, ChangeKind::Added { new: id.clone() }),
                Both((path, old_id), (_, new_id)) if old_id != new_id => {
                    let kind = ChangeKind::Modified {
                        old: old_id.clone(),
                        new: new_id.clone(),
                    };
                    (path, kind)
                }
                // Misma ruta y mismo blob: no hay cambio
                Both(..) => return None,
            };
            Some(DiffEntry {
                path: path.clone(),
                kind,
            })
        })
}
