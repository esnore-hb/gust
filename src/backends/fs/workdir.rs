use std::{fs, io, path::PathBuf};

use crate::objects::validate_entry_name;
use crate::workdir::{DirEntry, FileKind, WorkDir, WorkDirError, WorkDirMut, join_path};

use super::GUST_DIR;

/// # FsWorkDir
/// Lee y escribe los archivos del usuario directamente en una carpeta del disco.
///
/// Traduce las rutas relativas con `'/'` de [`WorkDir`] a rutas del sistema operativo bajo
/// `root`, y oculta de sus listados las carpetas que no se deben versionar:
/// [`GUST_DIR`] y `.git` en cualquier nivel, y `target` solo en la raíz.
///
/// ## Ejemplo
/// ```ignore
/// // Lista la raíz y lee un archivo
/// let workdir = FsWorkDir::new("/tmp/demo");
/// let entries = workdir.read_dir("")?;
/// let content = workdir.read_file("src/main.rs")?;
/// ```
///
/// ## Limitaciones conocidas (post-MVP)
/// - **Exclusiones fijas:** todavía no se lee un `.gitignore`.
/// - ***Symlinks* en rutas explícitas:** [`WorkDir::read_dir`] no los lista, pero si una ruta
///   pedida a mano pasa por uno, el sistema operativo lo sigue.
/// - **Permisos:** reescribir un archivo lo reemplaza por uno nuevo, así que pierde sus
///   permisos especiales (ej. el de ejecución).
#[derive(Debug, Clone)]
pub struct FsWorkDir {
    /// Raíz del directorio de trabajo (la misma de [`Layout::root`](super::Layout::root))
    root: PathBuf,
}

impl FsWorkDir {
    /// Abre el directorio de trabajo con raíz en `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        // `impl Into<PathBuf>` permite pasar un `&str`, un `String` o un `PathBuf`.
        // No toca el disco: si `root` no existe, falla la primera lectura.
        Self { root: root.into() }
    }

    /// Convierte una ruta de [`WorkDir`] (ej. `"src/main.rs"`, o `""` para la raíz) en una ruta
    /// del sistema bajo `root`, agregando un componente por cada segmento separado por `'/'`.
    ///
    /// Falla con [`WorkDirError::InvalidName`] si algún segmento está vacío o es `"."` o `".."`
    /// (ver [`validate_entry_name`]). Así ninguna ruta, ni siquiera una absoluta, puede salir de
    /// `root`.
    fn to_fs_path(&self, path: &str) -> Result<PathBuf, WorkDirError> {
        let mut fs_path = self.root.clone();
        // `"".split('/')` produce un segmento vacío, por eso la raíz se trata aparte
        if path.is_empty() {
            return Ok(fs_path);
        }
        for part in path.split('/') {
            if validate_entry_name(part).is_err() {
                return Err(WorkDirError::InvalidName(path.to_owned()));
            }
            fs_path.push(part);
        }
        Ok(fs_path)
    }

    /// Como [`FsWorkDir::to_fs_path`], para rutas que deben nombrar un archivo: además rechaza
    /// `""`, que es la raíz.
    fn to_file_path(&self, path: &str) -> Result<PathBuf, WorkDirError> {
        if path.is_empty() {
            return Err(WorkDirError::InvalidName(String::new()));
        }
        self.to_fs_path(path)
    }
}

/// Indica si la entrada `name` del directorio `dir` queda fuera del directorio de trabajo.
///
/// Importa también para no perder datos: restaurar un punto borra los archivos listados que no
/// estén en él, así que lo que se oculta aquí nunca se borra.
fn is_ignored(dir: &str, name: &str) -> bool {
    matches!(name, GUST_DIR | ".git") || (dir.is_empty() && name == "target")
}

/// Traduce un error de I/O sobre `path`: `io::ErrorKind::NotFound` pasa a
/// [`WorkDirError::NotFound`] y el resto se conserva como [`WorkDirError::Io`].
fn path_error(err: io::Error, path: &str) -> WorkDirError {
    match err.kind() {
        io::ErrorKind::NotFound => WorkDirError::NotFound(path.to_owned()),
        _ => WorkDirError::Io(err),
    }
}

impl WorkDir for FsWorkDir {
    /// Lista `dir` con `fs::read_dir`, usando el `file_type()` de cada entrada (que no sigue
    /// *symlinks*) para quedarse solo con archivos y directorios.
    ///
    /// Omite las carpetas ignoradas (ver [`FsWorkDir`]). Un nombre que no es UTF-8 válido no se
    /// puede guardar en un [`Tree`](crate::objects::Tree), así que falla con
    /// [`WorkDirError::InvalidName`] en vez de omitirlo en silencio.
    ///
    /// El orden de las entradas es el que entregue el sistema operativo.
    fn read_dir(&self, dir: &str) -> Result<Vec<DirEntry>, WorkDirError> {
        let fs_path = self.to_fs_path(dir)?;
        let mut entries = Vec::new();

        // El `?` aparece dos veces: abrir el directorio puede fallar, y leer cada entrada también
        for entry in fs::read_dir(fs_path).map_err(|err| path_error(err, dir))? {
            let entry = entry?;
            // `file_name` es un `OsString`; `into_string` falla si no es UTF-8 y lo devuelve
            let name = entry
                .file_name()
                .into_string()
                .map_err(|raw| WorkDirError::InvalidName(join_path(dir, &raw.to_string_lossy())))?;
            if is_ignored(dir, &name) {
                continue;
            }

            let file_type = entry.file_type()?;
            let kind = if file_type.is_file() {
                FileKind::File
            } else if file_type.is_dir() {
                FileKind::Dir
            } else {
                // *Symlinks*, *sockets*, etc.
                continue;
            };
            entries.push(DirEntry { name, kind });
        }
        Ok(entries)
    }

    /// Lee el archivo completo con `fs::read`; traduce `io::ErrorKind::NotFound` a
    /// [`WorkDirError::NotFound`].
    fn read_file(&self, path: &str) -> Result<Vec<u8>, WorkDirError> {
        fs::read(self.to_fs_path(path)?).map_err(|err| path_error(err, path))
    }
}

impl WorkDirMut for FsWorkDir {
    /// Crea las carpetas padres que falten y escribe `content` con
    /// [`write_atomic`](super::write_atomic), para no dejar archivos a medias si se interrumpe
    /// un *checkout*.
    fn write_file(&mut self, path: &str, content: &[u8]) -> Result<(), WorkDirError> {
        let fs_path = self.to_file_path(path)?;
        // `write_atomic` no crea carpetas; `create_dir_all` no falla si ya existen
        if let Some(parent) = fs_path.parent() {
            fs::create_dir_all(parent)?;
        }
        super::write_atomic(&fs_path, content)?;
        Ok(())
    }

    /// Borra el archivo y luego sube por sus carpetas padres borrando las que quedaron vacías,
    /// sin pasar nunca de `root`.
    fn remove_file(&mut self, path: &str) -> Result<(), WorkDirError> {
        let fs_path = self.to_file_path(path)?;
        fs::remove_file(&fs_path).map_err(|err| path_error(err, path))?;

        let mut current = fs_path.parent();
        while let Some(dir) = current {
            // `remove_dir` solo borra carpetas vacías: su error indica dónde detenerse
            if dir == self.root || fs::remove_dir(dir).is_err() {
                break;
            }
            current = dir.parent();
        }
        Ok(())
    }
}
