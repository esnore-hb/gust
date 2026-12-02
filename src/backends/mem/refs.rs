use std::collections::BTreeMap;

use crate::hash::HashStrategy;
use crate::refs::{Head, RefError, RefStore, validate_ref_name};

/// # MemoryRefs
/// Guarda `HEAD`, las referencias y su registro de cambios en estructuras en memoria.
///
/// El registro queda accesible con [`MemoryRefs::log`], para que las pruebas verifiquen qué
/// razones se registraron y en qué orden.
pub struct MemoryRefs<H: HashStrategy> {
    head: Head,
    refs: BTreeMap<String, H::Digest>,
    /// Razón de cada mutación exitosa, en el orden en que ocurrió
    log: Vec<String>,
}

impl<H: HashStrategy> MemoryRefs<H> {
    /// Crea un almacén vacío con `HEAD` apuntando a `initial_branch`, que aún no existe
    /// (igual que un repositorio recién inicializado).
    pub fn new(initial_branch: &str) -> Self {
        Self {
            head: Head::Branch(initial_branch.to_owned()),
            refs: BTreeMap::new(),
            log: Vec::new(),
        }
    }

    /// Razones registradas por `set_head` y `compare_and_swap`, de la más antigua a la más reciente.
    pub fn log(&self) -> &[String] {
        &self.log
    }
}

impl<H: HashStrategy> RefStore<H> for MemoryRefs<H> {
    fn get_head(&self) -> Result<Head, RefError> {
        Ok(self.head.clone())
    }

    /// Reemplaza `HEAD` y agrega `reason` al registro.
    fn set_head(&mut self, target: Head, reason: &str) -> Result<(), RefError> {
        let Head::Branch(name) = &target;
        validate_ref_name(name)?;
        self.log.push(format!("HEAD -> {name}: {reason}"));
        self.head = target;
        Ok(())
    }

    fn get_ref(&self, name: &str) -> Result<Option<H::Digest>, RefError> {
        validate_ref_name(name)?;
        Ok(self.refs.get(name).cloned())
    }

    /// Devuelve una copia del mapa: ya está ordenado por nombre.
    fn list_refs(&self) -> Result<BTreeMap<String, H::Digest>, RefError> {
        Ok(self.refs.clone())
    }

    /// Valida `name`, compara el valor actual con `expected` y, si coinciden, inserta o borra la
    /// entrada y registra `reason`. Si no coinciden, no modifica nada ni registra la razón.
    fn compare_and_swap(
        &mut self,
        name: &str,
        expected: Option<&H::Digest>,
        new: Option<H::Digest>,
        reason: &str,
    ) -> Result<(), RefError> {
        validate_ref_name(name)?;
        if self.refs.get(name) != expected {
            return Err(RefError::Conflict);
        }
        match new {
            Some(digest) => {
                self.refs.insert(name.to_owned(), digest);
            }
            None => {
                self.refs.remove(name);
            }
        }
        self.log.push(format!("{name}: {reason}"));
        Ok(())
    }
}
