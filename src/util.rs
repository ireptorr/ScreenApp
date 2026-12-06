//! Petits utilitaires partagés.

/// Chaîne Rust -> UTF-16 terminée par un zéro, pour les API "W".
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copie `s` dans un tampon UTF-16 de taille fixe (tronque, toujours terminé par 0).
pub fn copy_wide(dst: &mut [u16], s: &str) {
    let mut n = 0;
    for c in s.encode_utf16() {
        if n + 1 >= dst.len() {
            break;
        }
        dst[n] = c;
        n += 1;
    }
    dst[n] = 0;
}

pub fn loword(v: usize) -> u32 {
    (v & 0xFFFF) as u32
}

/// Coordonnées souris signées (multi-écrans : elles peuvent être négatives).
pub fn point_from_lparam(lp: isize) -> (i32, i32) {
    let x = (lp & 0xFFFF) as u16 as i16 as i32;
    let y = ((lp >> 16) & 0xFFFF) as u16 as i16 as i32;
    (x, y)
}
