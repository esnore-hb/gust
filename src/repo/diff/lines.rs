//! Abstracción para comparar contenidos línea a línea. El algoritmo concreto (ej. Myers) lo
//! pone un *backend* (ver `crate::backends::diff`).

/// Cantidad de bytes iniciales que revisa [`is_binary`] en busca de un `\0`.
const BINARY_SNIFF_LEN: usize = 8000;

/// # Line
/// Una línea del resultado de [`DiffStrategy::diff_lines`], con su salto de línea final si lo
/// tenía.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line<'a> {
    /// Presente en ambas versiones
    Same(&'a [u8]),
    /// Solo en la versión anterior
    Removed(&'a [u8]),
    /// Solo en la versión nueva
    Added(&'a [u8]),
}

/// # DiffStrategy
/// Define el algoritmo que compara dos contenidos línea a línea (ej. Myers o Patience).
///
/// A diferencia de [`HashStrategy`](crate::hash::HashStrategy), recibe `&self`: el algoritmo
/// no afecta ningún id, así que puede elegirse en cada llamada (ej. según una opción de la
/// línea de comandos).
///
/// ## Ejemplo
/// ```ignore
/// let lines = Similar::default().diff_lines(b"a\nb\nc\n", b"a\nB\nc\n");
/// // [Same("a\n"), Removed("b\n"), Added("B\n"), Same("c\n")]
/// ```
pub trait DiffStrategy {
    /// Devuelve la secuencia de líneas iguales, eliminadas y agregadas que transforma `old` en
    /// `new`. Ante un reemplazo, las líneas eliminadas van antes que las agregadas.
    fn diff_lines<'a>(&self, old: &'a [u8], new: &'a [u8]) -> Vec<Line<'a>>;
}

/// Indica si `content` parece binario: contiene un byte `\0` en sus primeros 8000 bytes.
///
/// Un diff línea a línea de un archivo binario no tiene sentido, así que conviene revisarlo
/// antes de llamar a [`DiffStrategy::diff_lines`].
pub fn is_binary(content: &[u8]) -> bool {
    content[..content.len().min(BINARY_SNIFF_LEN)].contains(&0)
}
