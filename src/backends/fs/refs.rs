use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    marker::PhantomData,
    path::{Path, PathBuf},
};

use crate::hash::HashStrategy;
use crate::refs::{Head, RefError, RefStore, validate_ref_name};

use super::{Layout, write_atomic};

/// Sufijo de los archivos de bloqueo; ningún componente de un nombre puede terminar así.
const LOCK_SUFFIX: &str = ".lock";

/// # FsRefs
/// Guarda `HEAD` y cada referencia como un archivo de texto dentro de `.gust/`, y registra cada
/// cambio con su razón en `.gust/logs/refs`.
///
/// Usa un archivo de bloqueo por referencia para que `compare_and_swap` sea atómico también
/// entre procesos distintos.
///
/// ## *Compare & swap* en disco
/// 1. Crea `refs/<name>.lock` con `OpenOptions::create_new`: si ya existe, otro proceso está
///    escribiendo y la operación falla con [`RefError::Conflict`].
/// 2. Lee el valor actual y lo compara con `expected`; si no coincide, borra el *lock* y falla.
/// 3. Escribe el nuevo valor en el *lock* y lo renombra sobre `refs/<name>` (o borra ambos si
///    `new` es `None`).
/// 4. Agrega una línea a `logs/refs` con la referencia, el valor anterior, el nuevo y `reason`.
///
/// ## Ejemplo
/// ```ignore
/// // Inicializa el repositorio y abre sus referencias
/// let layout = Layout::new("/tmp/demo");
/// layout.init("main")?;
/// let mut refs = FsRefs::<Sha1>::new(layout);
/// refs.advance_head(None, first_commit_id, "commit: inicial")?;
/// ```
///
/// ## Limitaciones conocidas (post-MVP)
/// - ***Locks* huérfanos:** si el proceso muere entre los pasos 1 y 3, el `.lock` queda en disco
///   y bloquea la referencia hasta que alguien lo borre a mano.
/// - **Rama y carpeta:** no pueden existir a la vez `"a"` y `"a/b"`, porque `"a"` tendría que
///   ser un archivo y una carpeta.
/// - **`HEAD` sin bloqueo:** si dos procesos llaman a `set_head` a la vez, gana el último.
#[derive(Debug, Clone)]
pub struct FsRefs<H: HashStrategy> {
    layout: Layout,
    // `H` solo fija el tipo de digest que se lee y escribe; no se guarda ningún valor de él
    _hash: PhantomData<H>,
}

impl<H: HashStrategy> FsRefs<H> {
    /// Abre las referencias de un repositorio ya inicializado con [`Layout::init`].
    pub fn new(layout: Layout) -> Self {
        Self {
            layout,
            _hash: PhantomData,
        }
    }

    /// Agrega a `file` la línea `<name> <old> <new> <reason>`, usando `-` si no hay valor.
    ///
    /// Los saltos de línea de `reason` se reemplazan por espacios, para que cada cambio ocupe
    /// exactamente una línea.
    fn write_log(
        file: &mut File,
        name: &str,
        old: Option<&H::Digest>,
        new: Option<&H::Digest>,
        reason: &str,
    ) -> io::Result<()> {
        let hex_len = H::DIGEST_LEN * 2;
        let mut line = Vec::with_capacity(name.len() + 2 * hex_len + reason.len() + 4);
        line.extend_from_slice(name.as_bytes());
        for value in [old, new] {
            line.push(b' ');
            match value {
                Some(digest) => line.extend_from_slice(hex::encode(digest.as_ref()).as_bytes()),
                None => line.push(b'-'),
            }
        }
        line.push(b' ');
        line.extend(reason.bytes().map(|b| match b {
            b'\n' | b'\r' => b' ',
            other => other,
        }));
        line.push(b'\n');
        file.write_all(&line)
    }

    /// Abre `logs/refs` para agregar al final, creándolo si no existe.
    fn open_log(&self) -> io::Result<File> {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.layout.refs_log_path())
    }

    /// Pasos 2 a 4 del *compare & swap*, con el *lock* `lock` ya creado.
    fn swap_locked(
        &self,
        name: &str,
        mut lock: File,
        lock_path: &Path,
        expected: Option<&H::Digest>,
        new: Option<H::Digest>,
        reason: &str,
    ) -> Result<(), RefError> {
        let current = self.get_ref(name)?;
        if current.as_ref() != expected {
            return Err(RefError::Conflict);
        }
        // El *log* se abre antes de modificar nada: si no se puede, la referencia queda igual
        let mut log = self.open_log()?;
        let path = self.layout.ref_path(name);

        match &new {
            Some(digest) => {
                let mut content = Vec::with_capacity(H::DIGEST_LEN * 2 + 1);
                content.extend_from_slice(hex::encode(digest.as_ref()).as_bytes());
                content.push(b'\n');
                lock.write_all(&content)?;
                lock.sync_all()?;
                drop(lock);
                fs::rename(lock_path, &path)?;
            }
            None => {
                if current.is_some() {
                    fs::remove_file(&path)?;
                }
                drop(lock);
                fs::remove_file(lock_path)?;
            }
        }

        Self::write_log(&mut log, name, current.as_ref(), new.as_ref(), reason)?;
        Ok(())
    }

    /// Borra las carpetas vacías que queden entre `path` y `refs/`, sin borrar `refs/`.
    fn remove_empty_parents(&self, path: &Path) {
        let refs_dir = self.layout.refs_dir();
        let mut current = path.parent();
        while let Some(dir) = current {
            // `remove_dir` falla si la carpeta tiene contenido: ahí se detiene
            if dir == refs_dir || fs::remove_dir(dir).is_err() {
                break;
            }
            current = dir.parent();
        }
    }

    /// Recorre la carpeta `dir` (cuyas referencias empiezan con `prefix`) y las agrega a `found`.
    fn collect_refs(
        &self,
        dir: &Path,
        prefix: &str,
        found: &mut BTreeMap<String, H::Digest>,
    ) -> Result<(), RefError> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let file_name = entry.file_name();
            let Some(part) = file_name.to_str() else {
                return Err(RefError::Corrupt("nombre de referencia que no es UTF-8"));
            };
            if part.ends_with(LOCK_SUFFIX) {
                continue;
            }

            let mut name = String::with_capacity(prefix.len() + part.len() + 1);
            name.push_str(prefix);
            name.push_str(part);

            if entry.file_type()?.is_dir() {
                name.push('/');
                self.collect_refs(&entry.path(), &name, found)?;
            } else if let Some(digest) = self.get_ref(&name)? {
                found.insert(name, digest);
            }
        }
        Ok(())
    }
}

/// Como [`validate_ref_name`], pero además reserva el sufijo [`LOCK_SUFFIX`]: una rama llamada
/// así chocaría con el archivo de bloqueo de otra.
fn check_name(name: &str) -> Result<(), RefError> {
    validate_ref_name(name)?;
    if name.split('/').any(|part| part.ends_with(LOCK_SUFFIX)) {
        return Err(RefError::InvalidName("el sufijo .lock está reservado"));
    }
    Ok(())
}

/// Ruta del *lock* de `path`: la misma con [`LOCK_SUFFIX`] al final.
///
/// No usa `Path::set_extension`, que convertiría `"v1.0"` en `"v1.lock"`.
fn lock_path_of(path: &Path) -> PathBuf {
    let mut lock = path.as_os_str().to_owned();
    lock.push(LOCK_SUFFIX);
    PathBuf::from(lock)
}

impl<H: HashStrategy> RefStore<H> for FsRefs<H> {
    /// Lee `.gust/HEAD` y lo interpreta como el nombre de una rama.
    ///
    /// Falla con [`RefError::Corrupt`] si el nombre está vacío o no es válido, y con
    /// [`RefError::Io`] si el archivo no existe (repositorio sin inicializar).
    fn get_head(&self) -> Result<Head, RefError> {
        let content = fs::read_to_string(self.layout.head_path())?;
        let name = content.trim_end_matches('\n');
        check_name(name).map_err(|_| RefError::Corrupt("HEAD no contiene una rama válida"))?;
        Ok(Head::Branch(name.to_owned()))
    }

    /// Reemplaza `.gust/HEAD` con escritura atómica y registra `reason` en el *log*.
    fn set_head(&mut self, target: Head, reason: &str) -> Result<(), RefError> {
        // `Head` solo tiene una variante, así que este patrón siempre calza
        let Head::Branch(name) = &target;
        check_name(name)?;

        let mut content = Vec::with_capacity(name.len() + 1);
        content.extend_from_slice(name.as_bytes());
        content.push(b'\n');

        let mut log = self.open_log()?;
        write_atomic(&self.layout.head_path(), &content)?;

        // En el *log* de `HEAD` no hay digests: la razón indica a qué rama se movió
        let mut entry = String::with_capacity(name.len() + reason.len() + 7);
        entry.push_str("rama ");
        entry.push_str(name);
        entry.push_str(": ");
        entry.push_str(reason);
        Self::write_log(&mut log, "HEAD", None, None, &entry)?;
        Ok(())
    }

    /// Lee `refs/<name>` y decodifica el hexadecimal con [`HashStrategy::digest_from_bytes`].
    ///
    /// Si el archivo no existe devuelve `Ok(None)`; si no es un *digest* válido, falla con
    /// [`RefError::Corrupt`].
    fn get_ref(&self, name: &str) -> Result<Option<H::Digest>, RefError> {
        check_name(name)?;
        let path = self.layout.ref_path(name);
        // Una carpeta agrupa referencias (ej. `"feat"` en `"feat/x"`), pero no es una
        if path.is_dir() {
            return Ok(None);
        }
        let content = match fs::read(path) {
            Ok(content) => content,
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err.into()),
        };

        let text = content.strip_suffix(b"\n").unwrap_or(&content);
        hex::decode(text)
            .ok()
            .and_then(|bytes| H::digest_from_bytes(&bytes))
            .map(Some)
            .ok_or(RefError::Corrupt(
                "la referencia no contiene un digest válido",
            ))
    }

    /// Recorre `refs/` recursivamente y arma el nombre de cada referencia uniendo las carpetas
    /// con `'/'`. Ignora los archivos `.lock` de escrituras en curso.
    fn list_refs(&self) -> Result<BTreeMap<String, H::Digest>, RefError> {
        let mut found = BTreeMap::new();
        self.collect_refs(&self.layout.refs_dir(), "", &mut found)?;
        Ok(found)
    }

    /// Actualiza `name` bajo un archivo de bloqueo; los pasos están descritos en [`FsRefs`].
    fn compare_and_swap(
        &mut self,
        name: &str,
        expected: Option<&H::Digest>,
        new: Option<H::Digest>,
        reason: &str,
    ) -> Result<(), RefError> {
        check_name(name)?;
        let path = self.layout.ref_path(name);
        let lock_path = lock_path_of(&path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        // `create_new` falla si el *lock* ya existe: comprobar y crear es una sola operación
        let lock = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(lock) => lock,
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                return Err(RefError::Conflict);
            }
            Err(err) => return Err(err.into()),
        };

        let removing = new.is_none();
        let result = self.swap_locked(name, lock, &lock_path, expected, new, reason);
        if result.is_err() {
            // Puede que el *lock* ya no exista (renombrado), así que se ignora el error
            let _ = fs::remove_file(&lock_path);
        }
        if removing || result.is_err() {
            self.remove_empty_parents(&path);
        }
        result
    }
}
