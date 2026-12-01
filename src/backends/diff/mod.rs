//! Algoritmos de diff por líneas concretos que implementan [`DiffStrategy`].
//!
//! Cada algoritmo se apoya en un *crate* externo; el resto del proyecto solo ve el trait.
//!
//! [`DiffStrategy`]: crate::repo::diff::DiffStrategy

mod similar;

pub use similar::Similar;