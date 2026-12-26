//! Prépare une capture pour la lecture du texte : niveaux de gris, texte foncé sur fond clair,
//! liens débarrassés de leur soulignement, agrandissement lissé. Le moteur de Windows est fait
//! pour des pages numérisées : sur du petit texte d'écran, il saute sinon des mots en gras et lit
//! « Pljyacy_poljcy » à la place d'un « Privacy policy » souligné.

/// Écart de luminosité à partir duquel un pixel se détache du fond.
const INK: i32 = 40;

/// Luminosité de chaque pixel BGRA.
fn gray(px: &[u8]) -> Vec<u8> {
    px.chunks_exact(4).map(|p| ((p[0] as u32 * 29 + p[1] as u32 * 150 + p[2] as u32 * 77) >> 8) as u8).collect()
}

/// Efface les soulignements : un trait fin et long, du texte juste au-dessus, rien dessous.
fn drop_underlines(g: &mut [u8], w: usize, h: usize) {
    let src = g.to_vec();
    let at = |x: usize, y: usize| src[y * w + x] as i32;
    let mut y = 6;
    while y + 5 < h {
        let mut x = 0;
        let mut found: Option<(i32, usize, i32)> = None; // teinte du trait, épaisseur, fond
        let mut last = 0;
        while x < w {
            let tone = at(x, y);
            let mut e = x + 1;
            while e < w && (at(e, y) - tone).abs() <= 12 {
                e += 1;
            }
            let len = e - x;
            // Suite d'un trait coupé par la jambe d'une lettre.
            let next = found.filter(|f| len >= 2 && x - last <= 8 && (f.0 - tone).abs() <= 12);
            let line = next.map(|f| (f.1, f.2)).or_else(|| if len >= 10 { underline(&at, x, e, y) } else { None });
            if let Some((thick, bg)) = line {
                for xx in x..e {
                    // La jambe d'un « p » ou d'un « y » traverse le trait : elle reste.
                    let crossed = (at(xx, y - 1) - bg).abs() > INK && (at(xx, y + thick) - bg).abs() > INK;
                    if !crossed {
                        for t in 0..thick {
                            g[(y + t) * w + xx] = bg as u8;
                        }
                    }
                }
                found = Some((tone, thick, bg));
                last = e;
            }
            x = e;
        }
        y += 1;
    }
}

/// Le segment `x..e` de la ligne `y` est-il un soulignement ? Renvoie son épaisseur et le fond.
fn underline(at: &impl Fn(usize, usize) -> i32, x: usize, e: usize, y: usize) -> Option<(usize, i32)> {
    let tone = at(x, y);
    let n = e - x;
    let mut above: Vec<i32> = (x..e).map(|x| at(x, y - 1)).collect();
    above.sort_unstable();
    let bg = above[n / 2];
    if (tone - bg).abs() <= INK {
        return None;
    }
    let ink = |y: usize| (x..e).filter(|&x| (at(x, y) - bg).abs() > INK).count();
    let max = if n >= 24 { 3 } else { 1 };
    let thick = (1..=max).find(|t| ink(y + t) * 3 < n)?;
    let clear = ink(y - 1) * 3 < n && ink(y + thick + 1) * 3 < n;
    let text = (2..=6).any(|d| ink(y - d) * 4 >= n);
    (clear && text).then_some((thick, bg))
}

/// Agrandissement ×`k` (bicubique) d'une image en niveaux de gris.
fn enlarge(g: &[u8], w: usize, h: usize, k: usize) -> Vec<u8> {
    // Poids des 4 voisins pour chacune des `k` positions dans un pixel.
    let cubic = |t: f32| {
        let t = t.abs();
        if t < 1.0 { 1.5 * t * t * t - 2.5 * t * t + 1.0 } else if t < 2.0 { -0.5 * t * t * t + 2.5 * t * t - 4.0 * t + 2.0 } else { 0.0 }
    };
    let weights: Vec<(i32, [f32; 4])> = (0..k)
        .map(|i| {
            let f = (i as f32 + 0.5) / k as f32 - 0.5;
            let b = f.floor();
            (b as i32 - 1, [0, 1, 2, 3].map(|j| cubic(f - (b - 1.0 + j as f32))))
        })
        .collect();
    let mix = |pos: usize, size: usize, get: &dyn Fn(usize) -> f32| {
        let (o, ws) = &weights[pos % k];
        (0..4).map(|j| ws[j] * get(((pos / k) as i32 + o + j as i32).clamp(0, size as i32 - 1) as usize)).sum::<f32>()
    };
    let mut wide = vec![0f32; w * k * h];
    for y in 0..h {
        for x in 0..w * k {
            wide[y * w * k + x] = mix(x, w, &|i| g[y * w + i] as f32);
        }
    }
    let mut out = vec![0u8; w * k * h * k];
    for y in 0..h * k {
        for x in 0..w * k {
            out[y * w * k + x] = mix(y, h, &|i| wide[i * w * k + x]).clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Image BGRA prête à lire, `k` fois plus grande.
pub fn prepare(px: &[u8], w: usize, h: usize, k: usize) -> Vec<u8> {
    let mut g = gray(px);
    drop_underlines(&mut g, w, h);
    let mut count = [0u32; 256];
    g.iter().for_each(|v| count[*v as usize] += 1);
    let common = (0..256).max_by_key(|i| count[*i]).unwrap_or(255);
    if common < 128 {
        g.iter_mut().for_each(|v| *v = 255 - *v);
    }
    let g = if k > 1 { enlarge(&g, w, h, k) } else { g };
    g.iter().flat_map(|v| [*v, *v, *v, 255]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas(rows: &[&str]) -> (Vec<u8>, usize, usize) {
        let w = rows[0].len();
        (rows.iter().flat_map(|r| r.bytes().map(|b| if b == b'#' { 230 } else { 20 })).collect(), w, rows.len())
    }

    #[test]
    fn underline_goes_letters_stay() {
        let blank = "..............................";
        let text = ".#..##..#.#..##..#..##..#.#...";
        let leg = "......#.......................";
        let line = "##############################";
        let (mut g, w, h) = canvas(&[blank, blank, blank, text, text, text, text, text, text, leg, line, leg, leg, blank, blank, blank]);
        let before = g.clone();
        drop_underlines(&mut g, w, h);
        assert_eq!(g[..10 * w], before[..10 * w]);
        assert!((0..w).all(|x| (g[10 * w + x] > 100) == (x == 6)));
    }

    #[test]
    fn bar_of_a_letter_stays() {
        let blank = "..............................";
        let bar = "...########################...";
        let stem = "..............##..............";
        let (mut g, w, h) = canvas(&[blank, blank, blank, blank, blank, blank, blank, bar, bar, stem, stem, stem, stem, stem, stem, blank]);
        let before = g.clone();
        drop_underlines(&mut g, w, h);
        assert_eq!(g, before);
    }

    #[test]
    fn enlarge_keeps_flat_areas() {
        let g = vec![77u8; 12];
        assert!(enlarge(&g, 4, 3, 3).iter().all(|v| (*v as i32 - 77).abs() <= 1));
    }
}
