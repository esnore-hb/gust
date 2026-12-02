use std::collections::BTreeMap;

use crate::objects::validate_entry_name;
use crate::workdir::{DirEntry, FileKind, WorkDir, WorkDirError, WorkDirMut};

/// # MemoryWorkDir
/// Simula un directorio de trabajo con un mapa de rutas completas a contenidos.
///
/// Solo guarda archivos: los directorios existen de forma implícita mientras contengan algún
/// archivo (ej. `"src/main.rs"` hace aparecer `"src"`), así que nunca hay directorios vacíos.
/// Para armar el escenario de una prueba se usa [`WorkDirMut::write_file`].
#[derive(Debug, Clone, Default)]
pub struct MemoryWorkDir {
    /// Ruta relativa con `'/'` (ej. `"src/main.rs"`) → contenido del archivo
    files: BTreeMap<String, Vec<u8>>,
}

impl WorkDir for MemoryWorkDir {
    /// Deduce las entradas de `dir` a partir de las rutas que empiezan con `"<dir>/"` (o de
    /// todas, si `dir` es la raíz): el primer segmento tras ese prefijo es un archivo si es el
    /// último, o un directorio si le siguen más. Cada nombre aparece una sola vez.
    ///
    /// Falla con [`WorkDirError::NotFound`] si ninguna ruta está bajo `dir` (salvo en la raíz,
    /// que siempre existe).
    fn read_dir(&self, dir: &str) -> Result<Vec<DirEntry>, WorkDirError> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        let mut found: BTreeMap<String, FileKind> = BTreeMap::new();
        for path in self.files.keys() {
            let Some(rest) = path.strip_prefix(&prefix) else {
                continue;
            };
            match rest.split_once('/') {
                Some((name, _)) => {
                    found.insert(name.to_owned(), FileKind::Dir);
                }
                None => {
                    found.insert(rest.to_owned(), FileKind::File);
                }
            }
        }
        if found.is_empty() && !dir.is_empty() {
            return Err(WorkDirError::NotFound(dir.to_owned()));
        }
        Ok(found
            .into_iter()
            .map(|(name, kind)| DirEntry { name, kind })
            .collect())
    }

    fn read_file(&self, path: &str) -> Result<Vec<u8>, WorkDirError> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| WorkDirError::NotFound(path.to_owned()))
    }
}

impl WorkDirMut for MemoryWorkDir {
    /// Inserta o reemplaza `path`.
    ///
    /// Falla con [`WorkDirError::InvalidName`] si `path` choca con un directorio implícito
    /// (ej. escribir `"src"` cuando ya existe `"src/main.rs"`) o al revés.
    fn write_file(&mut self, path: &str, content: &[u8]) -> Result<(), WorkDirError> {
        if path
            .split('/')
            .any(|part| validate_entry_name(part).is_err())
        {
            return Err(WorkDirError::InvalidName(path.to_owned()));
        }
        for (separator, _) in path.match_indices('/') {
            if self.files.contains_key(&path[..separator]) {
                return Err(WorkDirError::InvalidName(path.to_owned()));
            }
        }
        let descendant_prefix = format!("{path}/");
        if self
            .files
            .keys()
            .any(|existing| existing.starts_with(&descendant_prefix))
        {
            return Err(WorkDirError::InvalidName(path.to_owned()));
        }
        self.files.insert(path.to_owned(), content.to_vec());
        Ok(())
    }

    /// Quita `path` del mapa; sus directorios padres desaparecen solos si quedan vacíos.
    fn remove_file(&mut self, path: &str) -> Result<(), WorkDirError> {
        self.files
            .remove(path)
            .map(|_| ())
            .ok_or_else(|| WorkDirError::NotFound(path.to_owned()))
    }
}
