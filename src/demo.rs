//! Flujo de ejemplo de punta a punta: *snapshot* inicial, primer *commit*, creación de un
//! archivo, `add`, segundo *commit*, historial y los distintos *diffs* (entre *commits*, `show`
//! y `HEAD` contra el directorio de trabajo, con el detalle por líneas).
//!
//! Es genérico sobre el algoritmo de hash ([`HashStrategy`]), el almacén de objetos
//! ([`ObjectStore`]), las referencias ([`RefStore`]) y el directorio de trabajo
//! ([`WorkDirMut`]), así que funciona igual con los *backends* `mem` y `fs`. Crear el
//! repositorio en sí (ej. inicializar `.gust/`) depende del medio, por lo que queda a cargo
//! de quien construye los *backends* antes de llamar a [`run`].

use std::{collections::BTreeMap, error::Error};

use crate::{
    backends::diff::Similar,
    hash::{HashStrategy, Hex},
    objects::{Blob, Meta},
    refs::RefStore,
    repo::{
        commit::create_commit,
        diff::{
            ChangeKind, Changes, DiffEntry, DiffStrategy, Line, diff_commits, diff_workdir,
            is_binary, show_commit,
        },
        log::first_parent_log,
    },
    store::ObjectStore,
    workdir::WorkDirMut,
};

/// Error de cualquier paso del flujo.
type DemoError = Box<dyn Error + Send + Sync>;

/// Ruta del archivo que el flujo crea entre ambos *commits*.
pub const NEW_FILE: &str = "hello.txt";

/// Ruta del archivo que el flujo crea después del segundo *commit*, sin registrarlo.
pub const UNTRACKED_FILE: &str = "notes.txt";

/// Ejecuta el flujo completo y devuelve los ids de los dos *commits* (inicial y segundo).
///
/// El directorio de trabajo debe tener al menos un archivo, porque el primer *commit* no
/// puede estar vacío ([`crate::repo::commit::CommitError::NothingToCommit`]).
///
/// ## Ejemplo
/// ```ignore
/// // Mismo flujo, en RAM
/// let mut store = MemoryStore::default();
/// let mut refs = MemoryRefs::<Sha1>::new("main");
/// let mut workdir = MemoryWorkDir::default();
/// workdir.write_file("README.md", b"# gust\n")?;
/// let (first, second) = demo::run::<Sha1, _, _, _>(&mut store, &mut refs, &mut workdir)?;
/// ```
pub fn run<H, S, R, W>(
    store: &mut S,
    refs: &mut R,
    workdir: &mut W,
) -> Result<(H::Digest, H::Digest), DemoError>
where
    H: HashStrategy,
    S: ObjectStore,
    R: RefStore<H>,
    W: WorkDirMut,
{
    // Snapshot del directorio actual: guarda los blobs y arma el índice
    let mut index = workdir.snapshot::<H, S>(store)?;

    // Primer commit, sin padre
    let first = create_commit::<H, S, R>(store, refs, &index, "initial commit", empty_meta())?;
    println!("create commit {}\n\tinitial commit", Hex(first.as_ref()));

    // Crea un archivo nuevo en el directorio de trabajo
    workdir.write_file(NEW_FILE, b"Hello world\n")?;

    // Lo guarda en el store y lo anota en el index existente
    workdir.add::<H, S>(store, &mut index, NEW_FILE)?;

    // Segundo commit, con `first` como padre
    let second = create_commit::<H, S, R>(store, refs, &index, "Add hello.txt", empty_meta())?;
    println!("create commit {}\n\tAdd hello.txt", Hex(second.as_ref()));

    // Recorre el historial desde HEAD hasta el commit raíz
    for entry in first_parent_log::<H, S>(store, refs.resolve_head()?) {
        let (id, commit) = entry?;
        println!("read commit {:.7}\n\t{}", Hex(id.as_ref()), commit.message);
    }

    // Diff entre commits: el segundo agrega hello.txt y, al revés, aparece eliminado
    print_commit_diff::<H, S>(store, &first, &second, "diff first..second")?;
    print_commit_diff::<H, S>(store, &second, &first, "diff second..first")?;

    // show: el segundo commit contra su primer padre
    print_show::<H, S>(store, &second)?;

    // Cambios sin registrar: uno modificado y uno nuevo
    workdir.write_file(NEW_FILE, b"Hello world\nHello gust\n")?;
    workdir.write_file(UNTRACKED_FILE, b"pendiente: status\n")?;

    // HEAD contra el directorio de trabajo y el detalle por líneas de los modificados; el
    // algoritmo de diff por líneas es la única pieza concreta que elige el flujo
    let changes = print_workdir_diff::<H, S, R, W>(store, refs, workdir)?;
    print_line_diffs::<H, S, W, _>(store, workdir, &Similar::default(), &changes)?;

    Ok((first, second))
}

/// Muestra los cambios de `old` a `new` entre dos *commits*.
fn print_commit_diff<H: HashStrategy, S: ObjectStore>(
    store: &S,
    old: &H::Digest,
    new: &H::Digest,
    title: &str,
) -> Result<(), DemoError> {
    let changes = diff_commits::<H, S>(store, Some(old), new)?;
    print_changes(title, &changes);
    Ok(())
}

/// Muestra el *commit* `id` contra su primer padre, junto con su mensaje.
fn print_show<H: HashStrategy, S: ObjectStore>(store: &S, id: &H::Digest) -> Result<(), DemoError> {
    let (commit, changes) = show_commit::<H, S>(store, id)?;
    let title = format!("show {:.7} ({})", Hex(id.as_ref()), commit.message);
    print_changes(&title, &changes);
    Ok(())
}

/// Muestra los cambios entre `HEAD` y el directorio de trabajo, sin guardar blobs en el
/// store, y los devuelve para poder detallarlos.
fn print_workdir_diff<H, S, R, W>(
    store: &S,
    refs: &R,
    workdir: &W,
) -> Result<Changes<H::Digest>, DemoError>
where
    H: HashStrategy,
    S: ObjectStore,
    R: RefStore<H>,
    W: WorkDirMut,
{
    let changes = diff_workdir::<H, S, R, W>(store, refs, workdir)?;
    print_changes("diff HEAD..workdir", &changes);
    Ok(changes)
}

/// Muestra el diff por líneas de cada archivo modificado en `changes`.
///
/// El blob anterior está en el store, pero el nuevo no (`scan` no guarda nada), así que se
/// lee del directorio de trabajo.
fn print_line_diffs<H, S, W, D>(
    store: &S,
    workdir: &W,
    differ: &D,
    changes: &[DiffEntry<H::Digest>],
) -> Result<(), DemoError>
where
    H: HashStrategy,
    S: ObjectStore,
    W: WorkDirMut,
    D: DiffStrategy,
{
    for entry in changes {
        if let ChangeKind::Modified { old, .. } = &entry.kind {
            let before = store.read::<Blob<H>>(old)?;
            let after = workdir.read_file(&entry.path)?;
            println!("--- {}", entry.path);
            print_lines(differ, before.content(), &after);
        }
    }
    Ok(())
}

/// Imprime un cambio por línea con su letra: `A` agregado, `D` eliminado, `M` modificado.
fn print_changes<D>(title: &str, changes: &[DiffEntry<D>]) {
    println!("{title}");
    if changes.is_empty() {
        println!("\t(sin cambios)");
    }
    for entry in changes {
        let letter = match entry.kind {
            ChangeKind::Added { .. } => 'A',
            ChangeKind::Removed { .. } => 'D',
            ChangeKind::Modified { .. } => 'M',
        };
        println!("\t{letter} {}", entry.path);
    }
}

/// Imprime el diff por líneas con el prefijo de cada una: ` ` igual, `-` eliminada, `+` agregada.
fn print_lines<D: DiffStrategy>(differ: &D, old: &[u8], new: &[u8]) {
    if is_binary(old) || is_binary(new) {
        println!("\t(archivo binario)");
        return;
    }
    for line in differ.diff_lines(old, new) {
        let (prefix, text) = match line {
            Line::Same(text) => (' ', text),
            Line::Removed(text) => ('-', text),
            Line::Added(text) => ('+', text),
        };
        // Cada línea trae su `\n`, salvo la última si el archivo no termina en `\n`
        print!("\t{prefix}{}", String::from_utf8_lossy(text));
        if !text.ends_with(b"\n") {
            println!();
        }
    }
}

/// Metadatos vacíos, mientras no haya autor ni fecha configurables.
fn empty_meta() -> Meta {
    Meta {
        fields: BTreeMap::new(),
    }
}
