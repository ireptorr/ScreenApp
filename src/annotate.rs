//! Formes d'annotation et leur rendu (GDI pour les traits, pixels pour flou/surligneur).

use crate::util::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Rect,
    Arrow,
    Pen,
    Text,
    Highlight,
    Blur,
}

impl Tool {
    pub const ALL: [Tool; 6] = [Tool::Rect, Tool::Arrow, Tool::Pen, Tool::Text, Tool::Highlight, Tool::Blur];
    pub fn label(self) -> &'static str {
        match self {
            Tool::Rect => "Rectangle (1)",
            Tool::Arrow => "Flèche (2)",
            Tool::Pen => "Crayon (3)",
            Tool::Text => "Texte (4)",
            Tool::Highlight => "Surligneur (5)",
            Tool::Blur => "Flou / pixellisation (6)",
        }
    }
}

/// Couleurs proposées (COLORREF = 0x00BBGGRR).
pub const PALETTE: [u32; 6] = [0x003C3CE8, 0x0000C8FF, 0x005ABE28, 0x00EB6325, 0x00FFFFFF, 0x00000000];

/// Toutes les coordonnées sont celles de l'image plein écran.
#[derive(Clone)]
pub enum Shape {
    Rect { a: (i32, i32), b: (i32, i32), color: u32, size: i32 },
    Arrow { a: (i32, i32), b: (i32, i32), color: u32, size: i32 },
    Pen { pts: Vec<POINT>, color: u32, size: i32 },
    Text { at: (i32, i32), text: Vec<u16>, color: u32, height: i32 },
    Highlight { a: (i32, i32), b: (i32, i32), color: u32 },
    Blur { a: (i32, i32), b: (i32, i32), block: i32 },
}

impl Shape {
    /// Même forme dans un autre repère : p' = (p - o) / k (épaisseurs mises à l'échelle).
    pub fn mapped(&self, o: (i32, i32), k: f32) -> Shape {
        let m = |p: (i32, i32)| (((p.0 - o.0) as f32 / k).round() as i32, ((p.1 - o.1) as f32 / k).round() as i32);
        let sz = |v: i32| ((v as f32 / k).round() as i32).max(1);
        match self {
            Shape::Rect { a, b, color, size } => Shape::Rect { a: m(*a), b: m(*b), color: *color, size: sz(*size) },
            Shape::Arrow { a, b, color, size } => Shape::Arrow { a: m(*a), b: m(*b), color: *color, size: sz(*size) },
            Shape::Pen { pts, color, size } => Shape::Pen {
                pts: pts.iter().map(|p| { let q = m((p.x, p.y)); POINT { x: q.0, y: q.1 } }).collect(),
                color: *color,
                size: sz(*size),
            },
            Shape::Text { at, text, color, height } => Shape::Text { at: m(*at), text: text.clone(), color: *color, height: sz(*height) },
            Shape::Highlight { a, b, color } => Shape::Highlight { a: m(*a), b: m(*b), color: *color },
            Shape::Blur { a, b, block } => Shape::Blur { a: m(*a), b: m(*b), block: sz(*block) },
        }
    }

    pub fn start(tool: Tool, p: (i32, i32), color: u32, size: i32) -> Option<Shape> {
        Some(match tool {
            Tool::Rect => Shape::Rect { a: p, b: p, color, size },
            Tool::Arrow => Shape::Arrow { a: p, b: p, color, size },
            Tool::Pen => Shape::Pen { pts: vec![POINT { x: p.0, y: p.1 }], color, size },
            Tool::Highlight => Shape::Highlight { a: p, b: p, color },
            Tool::Blur => Shape::Blur { a: p, b: p, block: blur_block(size) },
            Tool::Text => return None,
        })
    }

    pub fn drag_to(&mut self, p: (i32, i32)) {
        match self {
            Shape::Rect { b, .. } | Shape::Arrow { b, .. } | Shape::Highlight { b, .. } | Shape::Blur { b, .. } => *b = p,
            Shape::Pen { pts, .. } => {
                let last = pts[pts.len() - 1];
                if last.x != p.0 || last.y != p.1 {
                    pts.push(POINT { x: p.0, y: p.1 });
                }
            }
            Shape::Text { .. } => {}
        }
    }

    /// Une forme trop petite (simple clic) est ignorée.
    pub fn is_meaningful(&self) -> bool {
        let far = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).abs() > 2 || (a.1 - b.1).abs() > 2;
        match self {
            Shape::Rect { a, b, .. } | Shape::Arrow { a, b, .. } | Shape::Highlight { a, b, .. } | Shape::Blur { a, b, .. } => far(*a, *b),
            Shape::Pen { pts, .. } => pts.len() > 1,
            Shape::Text { text, .. } => !text.is_empty(),
        }
    }

    fn is_pixel_op(&self) -> bool {
        matches!(self, Shape::Highlight { .. } | Shape::Blur { .. })
    }
}

pub fn blur_block(size: i32) -> i32 {
    4 + size * 2
}

pub fn text_height(size: i32) -> i32 {
    14 + size * 4
}

fn norm(a: (i32, i32), b: (i32, i32)) -> RECT {
    RECT { left: a.0.min(b.0), top: a.1.min(b.1), right: a.0.max(b.0), bottom: a.1.max(b.1) }
}

pub unsafe fn make_font(height: i32, weight: i32, face: &str) -> HFONT {
    CreateFontW(
        -height, 0, 0, 0, weight, 0, 0, 0,
        DEFAULT_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32,
        CLEARTYPE_QUALITY as u32, (DEFAULT_PITCH | FF_DONTCARE) as u32, wide(face).as_ptr(),
    )
}

unsafe fn round_pen(color: u32, width: i32) -> HPEN {
    let lb = LOGBRUSH { lbStyle: BS_SOLID, lbColor: color, lbHatch: 0 };
    ExtCreatePen((PS_GEOMETRIC | PS_SOLID | PS_ENDCAP_ROUND | PS_JOIN_ROUND) as u32, width.max(1) as u32, &lb, 0, null_mut())
}

/// Dessine une forme "trait" (ou l'aperçu pointillé d'une forme pixel) sur `dc`.
pub unsafe fn draw_gdi(dc: HDC, s: &Shape) {
    match s {
        Shape::Rect { a, b, color, size } => {
            let pen = round_pen(*color, *size);
            let op = SelectObject(dc, pen);
            let ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
            let r = norm(*a, *b);
            Rectangle(dc, r.left, r.top, r.right, r.bottom);
            SelectObject(dc, ob);
            SelectObject(dc, op);
            DeleteObject(pen);
        }
        Shape::Arrow { a, b, color, size } => {
            let (dx, dy) = ((b.0 - a.0) as f32, (b.1 - a.1) as f32);
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let (ux, uy) = (dx / len, dy / len);
            let head = ((*size * 4 + 10) as f32).min(len);
            let half = head * 0.55;
            let c = (b.0 as f32 - ux * head * 0.8, b.1 as f32 - uy * head * 0.8);
            let base = (b.0 as f32 - ux * head, b.1 as f32 - uy * head);
            let pen = round_pen(*color, *size);
            let op = SelectObject(dc, pen);
            MoveToEx(dc, a.0, a.1, null_mut());
            LineTo(dc, c.0 as i32, c.1 as i32);
            SelectObject(dc, op);
            DeleteObject(pen);
            let pts = [
                POINT { x: b.0, y: b.1 },
                POINT { x: (base.0 - uy * half) as i32, y: (base.1 + ux * half) as i32 },
                POINT { x: (base.0 + uy * half) as i32, y: (base.1 - ux * half) as i32 },
            ];
            let brush = CreateSolidBrush(*color);
            let thin = CreatePen(PS_SOLID, 1, *color);
            let ob = SelectObject(dc, brush);
            let op = SelectObject(dc, thin);
            Polygon(dc, pts.as_ptr(), 3);
            SelectObject(dc, ob);
            SelectObject(dc, op);
            DeleteObject(brush);
            DeleteObject(thin);
        }
        Shape::Pen { pts, color, size } => {
            let pen = round_pen(*color, *size);
            let op = SelectObject(dc, pen);
            Polyline(dc, pts.as_ptr(), pts.len() as i32);
            SelectObject(dc, op);
            DeleteObject(pen);
        }
        Shape::Text { at, text, color, height } => {
            let font = make_font(*height, FW_SEMIBOLD as i32, "Segoe UI");
            let of = SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, *color);
            TextOutW(dc, at.0, at.1, text.as_ptr(), text.len() as i32);
            SelectObject(dc, of);
            DeleteObject(font);
        }
        Shape::Highlight { a, b, .. } | Shape::Blur { a, b, .. } => {
            // Aperçu pendant le tracé ; l'effet réel est appliqué au relâchement.
            let r = norm(*a, *b);
            let pen = CreatePen(PS_DOT, 1, 0x00FFFFFF);
            let op = SelectObject(dc, pen);
            let ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
            SetBkMode(dc, OPAQUE as _);
            SetBkColor(dc, 0);
            Rectangle(dc, r.left, r.top, r.right, r.bottom);
            SelectObject(dc, ob);
            SelectObject(dc, op);
            DeleteObject(pen);
        }
    }
}

/// Applique une forme "pixel" sur un tampon BGRA de taille w×h dont l'origine image est `org`.
fn apply_pixels(px: &mut [u8], w: i32, h: i32, org: (i32, i32), s: &Shape) {
    let (a, b) = match s {
        Shape::Highlight { a, b, .. } | Shape::Blur { a, b, .. } => (*a, *b),
        _ => return,
    };
    let r = norm(a, b);
    let x0 = (r.left - org.0).clamp(0, w);
    let x1 = (r.right - org.0).clamp(0, w);
    let y0 = (r.top - org.1).clamp(0, h);
    let y1 = (r.bottom - org.1).clamp(0, h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let idx = |x: i32, y: i32| ((y * w + x) * 4) as usize;
    match s {
        Shape::Highlight { color, .. } => {
            // Effet "marqueur" : multiplication par la couleur.
            let (cr, cg, cb) = ((color & 0xFF) as u32, ((color >> 8) & 0xFF) as u32, ((color >> 16) & 0xFF) as u32);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = idx(x, y);
                    px[i] = (px[i] as u32 * cb / 255) as u8;
                    px[i + 1] = (px[i + 1] as u32 * cg / 255) as u8;
                    px[i + 2] = (px[i + 2] as u32 * cr / 255) as u8;
                }
            }
        }
        Shape::Blur { block, .. } => {
            // Pixellisation : chaque bloc prend la couleur moyenne.
            let bs = (*block).max(2);
            let mut by = y0;
            while by < y1 {
                let ey = (by + bs).min(y1);
                let mut bx = x0;
                while bx < x1 {
                    let ex = (bx + bs).min(x1);
                    let (mut sb, mut sg, mut sr, mut n) = (0u32, 0u32, 0u32, 0u32);
                    for y in by..ey {
                        for x in bx..ex {
                            let i = idx(x, y);
                            sb += px[i] as u32;
                            sg += px[i + 1] as u32;
                            sr += px[i + 2] as u32;
                            n += 1;
                        }
                    }
                    let (vb, vg, vr) = ((sb / n) as u8, (sg / n) as u8, (sr / n) as u8);
                    for y in by..ey {
                        for x in bx..ex {
                            let i = idx(x, y);
                            px[i] = vb;
                            px[i + 1] = vg;
                            px[i + 2] = vr;
                        }
                    }
                    bx = ex;
                }
                by = ey;
            }
        }
        _ => {}
    }
}

/// Recompose l'image annotée : base + toutes les formes, dans l'ordre.
/// `dc` sélectionne le DIB dont `bits` est la mémoire ; `org` = coin haut-gauche dans l'image.
pub unsafe fn render(dc: HDC, bits: *mut u8, base: &[u8], w: i32, h: i32, org: (i32, i32), shapes: &[Shape]) {
    let px = std::slice::from_raw_parts_mut(bits, (w * h * 4) as usize);
    px.copy_from_slice(base);
    SetViewportOrgEx(dc, -org.0, -org.1, null_mut());
    for s in shapes {
        if s.is_pixel_op() {
            GdiFlush(); // terminer les tracés GDI avant de toucher aux pixels
            apply_pixels(px, w, h, org, s);
        } else {
            draw_gdi(dc, s);
        }
    }
    GdiFlush();
    SetViewportOrgEx(dc, 0, 0, null_mut());
    // GDI remet l'alpha à 0 là où il dessine : on rend tout opaque.
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
}
