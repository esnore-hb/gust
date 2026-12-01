//! Estrategia SHA-1 basada en el *crate* `sha1`.
//!
//! ## Limitaciones conocidas (post-MVP)
//! - **SHA-1 ya no es resistente a colisiones:** basta para detectar corrupción accidental,
//!   pero no protege contra un atacante que fabrique dos objetos con el mismo id. Agregar
//!   `Sha256` (con el *crate* `sha2`) es cuestión de otra implementación de [`HashStrategy`]
//!   con `Digest = [u8; 32]`, sin tocar el resto del código.
use sha1::{Digest, Sha1 as Sha1Hasher};

use crate::hash::HashStrategy;

/// # Sha1
/// Estrategia de *hash* SHA-1, con *digests* de 20 bytes.
///
/// Es un tipo sin datos: solo se usa como parámetro genérico (ej. `Blob<Sha1>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sha1;

impl HashStrategy for Sha1 {
    type Digest = [u8; 20];
    const DIGEST_LEN: usize = 20;

    /// Calcula el SHA-1 de `data` en un solo paso con `sha1::Sha1::digest`.
    fn hash(data: &[u8]) -> Self::Digest {
        use sha1::{Digest, Sha1};
        let mut hasher = Sha1::new();
        hasher.update(data);
        let result = hasher.finalize();
        let mut digest = [0u8; Self::DIGEST_LEN];
        digest.copy_from_slice(&result);
        digest
    }

    /// Copia `bytes` en un `[u8; 20]`; con un largo distinto devuelve `None`
    /// (basta `<[u8; 20]>::try_from(bytes).ok()`).
    fn digest_from_bytes(bytes: &[u8]) -> Option<Self::Digest> {
        if bytes.len() != Self::DIGEST_LEN {
            return None;
        }
        let mut digest = [0u8; Self::DIGEST_LEN];
        digest.copy_from_slice(bytes);

        Some(digest)
    }
}
