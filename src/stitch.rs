//! Assemblage d'une capture défilante : retrouve de combien la page a bougé entre deux images
//! d'une même zone, et n'ajoute que les lignes nouvelles. Calcul pur, sans Windows :
//! `rustc --test src/stitch.rs` lance les tests sur n'importe quel système.
//!
//! Chaque ligne est découpée en segments dont on garde une empreinte. Comparer des segments
//! plutôt que des lignes entières permet d'ignorer ce qui ne défile pas : en-tête ou menu
//! collant, bulle d'aide flottante, publicité animée, barre de défilement.

/// Empreinte d'une image : `cols` segments par ligne, bit 0 à 1 si le segment n'est pas uni.
#[derive(Clone)]
pub struct Sig {
    cells: Vec<u32>,
    cols: usize,
    rows: usize,
}

impl Sig {
    /// `px` : pixels BGRA de haut en bas (l'alpha est ignoré).
    pub fn of(px: &[u8], w: usize, h: usize) -> Sig {
        let cols = (w / 32).clamp(1, 24);
        let mut cells = Vec::with_capacity(cols * h);
        for row in px.chunks_exact(w * 4).take(h) {
            for c in 0..cols {
                let seg = &row[c * w / cols * 4..(c + 1) * w / cols * 4];
                let first = [seg[0], seg[1], seg[2]];
                let (mut hash, mut busy) = (0x811C_9DC5u32, 0u32);
                for p in seg.chunks_exact(4) {
                    if p[..3] != first {
                        busy = 1;
                    }
                    let v = p[0] as u32 | (p[1] as u32) << 8 | (p[2] as u32) << 16;
                    hash = (hash ^ v).wrapping_mul(0x0100_0193).rotate_left(5);
                }
                cells.push(hash & !1 | busy);
            }
        }
        Sig { cells, cols, rows: h }
    }

    fn at(&self, y: usize, c: usize) -> u32 {
        self.cells[y * self.cols + c]
    }

    /// Le segment porte-t-il un repère (dessin, ou changement par rapport à la ligne du dessus) ?
    fn marks(&self, y: usize, c: usize) -> bool {
        let v = self.at(y, c);
        v & 1 == 1 || (y > 0 && v != self.at(y - 1, c))
    }

    /// Les deux images montrent la même chose (à un curseur clignotant ou une petite animation près).
    pub fn same(&self, other: &Sig) -> bool {
        let changed = self.cells.iter().zip(&other.cells).filter(|(a, b)| a != b).count();
        if changed == 0 {
            return true;
        }
        let marks = (0..self.rows).flat_map(|y| (0..self.cols).map(move |c| (y, c))).filter(|&(y, c)| self.marks(y, c) || other.marks(y, c)).count();
        changed * 50 < marks
    }
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// La page n'a pas bougé.
    Same,
    /// Elle a avancé de ce nombre de lignes, ajoutées à l'image.
    Added(usize),
    /// Aucun recouvrement sûr : rien n'est ajouté.
    Lost,
}

pub struct Stitcher {
    w: usize,
    h: usize,
    out: Vec<u8>,
    prev: Sig,
    foot: usize,
    last: usize, // dernier décalage : départage les pages au motif répété
}

/// Lignes minimales communes à deux images successives.
const OVERLAP: usize = 16;

impl Stitcher {
    pub fn new(px: Vec<u8>, w: usize, h: usize) -> Stitcher {
        let prev = Sig::of(&px, w, h);
        Stitcher { w, h, out: px, prev, foot: 0, last: 0 }
    }

    pub fn sig(&self) -> &Sig {
        &self.prev
    }

    pub fn height(&self) -> usize {
        self.out.len() / (self.w * 4)
    }

    pub fn finish(self) -> Vec<u8> {
        self.out
    }

    /// Décalage vertical entre l'image précédente et `cur`.
    fn shift(&self, cur: &Sig) -> Option<usize> {
        // Repères de la nouvelle image qui ont bougé : ce qui est resté en place ne dit rien.
        let cells: Vec<(usize, usize, u32)> = (0..self.h)
            .flat_map(|y| (0..cur.cols).map(move |c| (y, c)))
            .filter(|&(y, c)| cur.marks(y, c) && cur.at(y, c) != self.prev.at(y, c))
            .map(|(y, c)| (y, c, cur.at(y, c)))
            .collect();
        let need = (cells.len() / 10).max(8);
        let mut best: Option<(f32, usize)> = None;
        for d in 1..self.h.saturating_sub(OVERLAP) {
            let end = cells.partition_point(|c| c.0 < self.h - d);
            if end < need {
                break; // plus le décalage est grand, moins il reste de repères communs
            }
            let allowed = end * 2 / 5;
            let mut miss = 0;
            for &(y, c, v) in &cells[..end] {
                if self.prev.at(y + d, c) != v {
                    miss += 1;
                    if miss > allowed {
                        break;
                    }
                }
            }
            if miss > allowed {
                continue;
            }
            let score = 1.0 - miss as f32 / end as f32;
            let better = match best {
                None => true,
                Some((s, b)) => score > s + 0.02 || (score > s - 0.02 && d.abs_diff(self.last) < b.abs_diff(self.last)),
            };
            if better {
                best = Some((score, d));
            }
        }
        best.map(|b| b.1)
    }

    /// Hauteurs (haut, bas) occupées par des éléments collants, qui ne suivent pas la page.
    fn sticky(&self, cur: &Sig, d: usize) -> (usize, usize) {
        let h = self.h;
        let stuck = |y: usize| {
            (0..cur.cols).any(|c| {
                let v = cur.at(y, c);
                v & 1 == 1 && v == self.prev.at(y, c) && (y == 0 || v != cur.at(y - 1, c)) && (y + d >= h || self.prev.at(y + d, c) != v)
            })
        };
        let head = (0..h * 2 / 5).rev().find(|&y| stuck(y)).map_or(0, |y| y + 1);
        // Marge : l'ombre d'une barre collante déborde un peu sur la page.
        let foot = (h * 3 / 5..h).find(|&y| stuck(y)).map_or(0, |y| h - y + 8);
        (head, foot)
    }

    /// Ajoute l'image suivante de la zone.
    pub fn push(&mut self, px: &[u8], cur: Sig) -> Step {
        if cur.same(&self.prev) {
            return Step::Same;
        }
        let Some(d) = self.shift(&cur) else { return Step::Lost };
        let (head, foot) = self.sticky(&cur, d);
        let room = self.h - d;
        let foot = foot.max(self.foot);
        let foot = if room > head { foot.min(room - head) } else { foot.min(room) };
        // Le bas de l'image est remplacé par celui de la nouvelle : un pied de page collant
        // n'apparaît donc qu'une fois, tout en bas.
        let row = self.w * 4;
        self.out.truncate(self.out.len() - foot * row);
        self.out.reserve_exact((foot + d) * row);
        self.out.extend_from_slice(&px[(self.h - foot - d) * row..self.h * row]);
        self.prev = cur;
        self.foot = foot;
        self.last = d;
        Step::Added(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 400;
    const H: usize = 300;

    fn rnd(s: &mut u32) -> u32 {
        *s ^= *s << 13;
        *s ^= *s >> 17;
        *s ^= *s << 5;
        *s
    }

    /// Longue page : lignes de « texte » de 12 px séparées de blanc.
    fn page(h: usize) -> Vec<u8> {
        let mut s = 7;
        let mut px = vec![255u8; W * h * 4];
        for y in 0..h {
            if y % 20 < 12 {
                let end = 100 + (y / 20 * 37) % 250;
                for x in 20..end {
                    if rnd(&mut s) % 3 == 0 {
                        px[(y * W + x) * 4..][..3].copy_from_slice(&[20, 20, 20]);
                    }
                }
            }
        }
        px
    }

    fn view(page: &[u8], y: usize) -> Vec<u8> {
        page[y * W * 4..(y + H) * W * 4].to_vec()
    }

    fn paint(v: &mut [u8], x: usize, y: usize, w: usize, h: usize, seed: u32) {
        let mut s = seed;
        for yy in y..y + h {
            for xx in x..x + w {
                let c = rnd(&mut s) as u8;
                v[(yy * W + xx) * 4..][..3].copy_from_slice(&[c, 90, 200]);
            }
        }
    }

    fn run(offsets: &[usize], decorate: impl Fn(&mut Vec<u8>, usize)) -> (Vec<u8>, Vec<Step>) {
        let p = page(2000);
        let frame = |i: usize| {
            let mut v = view(&p, offsets[i]);
            decorate(&mut v, i);
            v
        };
        let mut st = Stitcher::new(frame(0), W, H);
        let steps = (1..offsets.len())
            .map(|i| {
                let v = frame(i);
                let sig = Sig::of(&v, W, H);
                st.push(&v, sig)
            })
            .collect();
        (st.finish(), steps)
    }

    #[test]
    fn plain_page() {
        let (out, steps) = run(&[0, 100, 233, 233, 400, 650], |_, _| {});
        assert_eq!(steps, [Step::Added(100), Step::Added(133), Step::Same, Step::Added(167), Step::Added(250)]);
        assert!(out == page(2000)[..950 * W * 4]);
    }

    #[test]
    fn sticky_header_footer_once() {
        let deco = |v: &mut Vec<u8>, _: usize| {
            paint(v, 0, 0, W, 40, 11);
            paint(v, 0, H - 30, W, 30, 12);
        };
        let (out, _) = run(&[0, 100, 200, 290], deco);
        let mut want = page(2000)[..590 * W * 4].to_vec();
        paint(&mut want, 0, 0, W, 40, 11);
        paint(&mut want, 0, 590 - 30, W, 30, 12);
        assert!(out == want);
    }

    #[test]
    fn floating_bubble_and_animation() {
        let deco = |v: &mut Vec<u8>, i: usize| {
            paint(v, 340, H - 50, 40, 40, 21); // bulle fixe
            paint(v, 360, 60, 30, 60, 100 + i as u32); // animation
        };
        let (out, steps) = run(&[0, 90, 180, 270], deco);
        assert_eq!(steps, [Step::Added(90), Step::Added(90), Step::Added(90)]);
        // Une seule bulle, en bas : le texte entre les deux est intact.
        let mut want = page(2000)[..570 * W * 4].to_vec();
        paint(&mut want, 340, 570 - 50, 40, 40, 21);
        let from = 130 * W * 4;
        assert!(out[from..] == want[from..]);
    }

    #[test]
    fn unrelated_image_is_lost() {
        let (out, steps) = run(&[0, 900], |_, _| {});
        assert_eq!(steps, [Step::Lost]);
        assert_eq!(out.len(), W * H * 4);
    }

    #[test]
    fn blinking_caret_is_same() {
        let (_, steps) = run(&[50, 50], |v, i| if i == 1 { paint(v, 200, 40, 2, 3, 5) });
        assert_eq!(steps, [Step::Same]);
    }
}
