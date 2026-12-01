//! Operaciones del repositorio: la lógica del repo que combina las abstracciones ([`ObjectStore`],
//! [`RefStore`], [`WorkDir`]) sin depender de ningún *backend* concreto.
//!
//! ## Organización
//! | Módulo     | Contenido                                                          |
//! |------------|--------------------------------------------------------------------|
//! | [`commit`] | Construye *trees* a partir de un *index* y registra *commits*      |
//! | [`log`]    | Recorre el historial de *commits*                                  |
//! | [`diff`]   | Compara *trees*, *commits* y el directorio de trabajo              |
//!
//! Las capas inferiores (`hash`, `objects`, `index`, `store`, `refs`, `workdir`) nunca dependen
//! de este módulo.
//!
//! [`ObjectStore`]: crate::store::ObjectStore
//! [`RefStore`]: crate::refs::RefStore
//! [`WorkDir`]: crate::workdir::WorkDir

pub mod commit;
pub mod diff;
pub mod log;
