//! Estrategia de diff por líneas basada en el *crate* `similar`.

use similar::{Algorithm, DiffTag, capture_diff_slices};

use crate::repo::diff::{DiffStrategy, Line};

/// # Similar
/// Compara contenidos línea a línea con el *crate* `similar`, usando el algoritmo elegido.
///
/// Por defecto usa Myers, el mismo que Git.
#[derive(Debug, Clone, Copy)]
pub struct Similar {
    /// Algoritmo de `similar` a usar (ej. `Algorithm::Patience`)
    pub algorithm: Algorithm,
}

impl Default for Similar {
    fn default() -> Self {
        Self {
            algorithm: Algorithm::Myers,
        }
    }
}

impl DiffStrategy for Similar {
    /// Separa ambos contenidos en líneas (conservando el `\n`) y traduce cada operación de
    /// `similar` a [`Line`]. En `Delete` el rango nuevo es vacío y en `Insert` lo es el anterior,
    /// así que todo lo que no es `Equal` se resuelve igual que un `Replace`.
    fn diff_lines<'a>(&self, old: &'a [u8], new: &'a [u8]) -> Vec<Line<'a>> {
        // contiene las lineas en el vector como referencias a slices, cada una termina con `\n`,
        // salvo la última que puede no contener `\n`
        let old_lines: Vec<&[u8]> = old.split_inclusive(|&b| b == b'\n').collect();
        let new_lines: Vec<&[u8]> = new.split_inclusive(|&b| b == b'\n').collect();

        // Peor caso: ninguna línea coincide (todo `old` eliminado y todo `new` agregado)
        let mut out = Vec::with_capacity(old_lines.len() + new_lines.len());
        // Cada operación cubre un rango de líneas en `old` y otro en `new`
        for op in capture_diff_slices(self.algorithm, &old_lines, &new_lines) {
            // traduce la operción resultante al tipo Line`
            let (tag, old_range, new_range) = op.as_tag_tuple();
            if tag == DiffTag::Equal {
                // Iguales en ambos: da lo mismo tomarlas de `old` o de `new`
                out.extend(old_lines[old_range].iter().map(|&line| Line::Same(line)));
            } else {
                // Delete (rango nuevo vacío), Insert (rango anterior vacío) o Replace;
                // las eliminadas van antes que las agregadas, como pide el trait
                out.extend(old_lines[old_range].iter().map(|&line| Line::Removed(line)));
                out.extend(new_lines[new_range].iter().map(|&line| Line::Added(line)));
            }
        }
        out
    }
}