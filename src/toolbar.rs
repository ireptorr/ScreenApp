//! Barre d'outils dessinée à la main (GDI), affichée sous la zone sélectionnée.

use crate::annotate::{make_font, Tool};
use crate::util::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Btn {
    Select,
    Text,
    Tool(Tool),
    Color,
    Undo,
    Cancel,
    Ok,
}

impl Btn {
    pub fn label(self) -> &'static str {
        match self {
            Btn::Select => "Sélectionner la zone à capturer (S)",
            Btn::Text => "Copier le texte de la zone (O)",
            Btn::Tool(t) => t.label(),
            Btn::Color => "Couleur : ouvrir la palette (C : suivante, molette : épaisseur)",
            Btn::Undo => "Annuler le dernier trait (Ctrl+Z)",
            Btn::Cancel => "Abandonner (Échap)",
            Btn::Ok => "Capturer (Entrée)",
        }
    }
}

pub struct Layout {
    pub bar: RECT,
    pub buttons: Vec<(Btn, RECT)>,
}

/// Barre fixe en haut, centrée sur le moniteur principal (mode « barre dès l'appui »).
pub fn layout_top(origin: (i32, i32), mon_w: i32, scale: f32) -> Layout {
    let mut l = layout_inner(true, scale);
    let w = l.bar.right - l.bar.left;
    let x = origin.0 + (mon_w - w) / 2;
    let y = origin.1 + (16.0 * scale) as i32;
    l.shift(x, y);
    l
}

/// Place la barre sous la sélection, sinon au-dessus, sinon à l'intérieur.
pub fn layout(sel: RECT, screen_w: i32, screen_h: i32, scale: f32) -> Layout {
    let mut l = layout_inner(false, scale);
    let (width, height) = (l.bar.right, l.bar.bottom);
    let s = |v: f32| (v * scale).round() as i32;
    let margin = s(8.0);
    let y = if sel.bottom + margin + height <= screen_h {
        sel.bottom + margin
    } else if sel.top - margin - height >= 0 {
        sel.top - margin - height
    } else {
        (sel.bottom - margin - height).max(0)
    };
    let x = sel.left.min(screen_w - width).max(0);
    l.shift(x, y);
    l
}

impl Layout {
    fn shift(&mut self, dx: i32, dy: i32) {
        let mv = |r: &mut RECT| {
            r.left += dx;
            r.right += dx;
            r.top += dy;
            r.bottom += dy;
        };
        mv(&mut self.bar);
        for (_, r) in &mut self.buttons {
            mv(r);
        }
    }
}

/// Barre placée en (0, 0).
fn layout_inner(with_select: bool, scale: f32) -> Layout {
    let s = |v: f32| (v * scale).round() as i32;
    let btn = s(34.0);
    let pad = s(4.0);
    let gap = s(10.0);
    let mut order: Vec<Option<Btn>> = Vec::new();
    if with_select {
        // Barre dès l'appui : deux façons de tracer la zone, en image ou en texte.
        order.extend([Some(Btn::Select), Some(Btn::Text), None]);
    }
    order.extend(Tool::ALL.iter().map(|t| Some(Btn::Tool(*t))));
    order.extend([None, Some(Btn::Color), Some(Btn::Undo), None]);
    if !with_select {
        order.push(Some(Btn::Text)); // zone déjà tracée : copier son texte
    }
    order.extend([Some(Btn::Cancel), Some(Btn::Ok)]);
    let width = pad * 2
        + order.iter().map(|b| if b.is_some() { btn } else { gap }).sum::<i32>();
    let height = btn + pad * 2;
    let (x, y) = (0, 0);

    let mut buttons = Vec::new();
    let mut cx = x + pad;
    for b in order {
        match b {
            Some(b) => {
                buttons.push((b, RECT { left: cx, top: y + pad, right: cx + btn, bottom: y + pad + btn }));
                cx += btn;
            }
            None => cx += gap,
        }
    }
    Layout { bar: RECT { left: x, top: y, right: x + width, bottom: y + height }, buttons }
}

pub fn hit(l: &Layout, x: i32, y: i32) -> Option<Btn> {
    l.buttons
        .iter()
        .find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
        .map(|(b, _)| *b)
}

pub fn contains(l: &Layout, x: i32, y: i32) -> bool {
    let r = l.bar;
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

unsafe fn fill(dc: HDC, r: &RECT, color: u32) {
    let b = CreateSolidBrush(color);
    FillRect(dc, r, b);
    DeleteObject(b);
}

unsafe fn with_pen(dc: HDC, color: u32, w: i32, f: impl FnOnce()) {
    let lb = LOGBRUSH { lbStyle: BS_SOLID, lbColor: color, lbHatch: 0 };
    let pen = ExtCreatePen((PS_GEOMETRIC | PS_SOLID | PS_ENDCAP_ROUND | PS_JOIN_ROUND) as u32, w.max(1) as u32, &lb, 0, null_mut());
    let op = SelectObject(dc, pen);
    let ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
    f();
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(pen);
}

unsafe fn glyph(dc: HDC, r: &RECT, text: &str, color: u32, size: i32) {
    let font = make_font(size, FW_NORMAL as i32, "Segoe MDL2 Assets");
    let of = SelectObject(dc, font);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, color);
    let mut t = wide(text);
    let mut rr = *r;
    DrawTextW(dc, t.as_mut_ptr(), -1, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    SelectObject(dc, of);
    DeleteObject(font);
}

pub struct Look {
    pub tool: Tool,
    pub color: u32,
    pub hover: Option<Btn>,
    pub can_undo: bool,
    pub picking: bool,
    pub text: bool, // tracé en mode texte (copie du texte de la zone)
}

pub unsafe fn draw(dc: HDC, l: &Layout, look: &Look, scale: f32) {
    let s = |v: f32| (v * scale).round() as i32;
    use crate::overlay::{ACCENT, PAL_ACCENT_SOFT, PAL_BG as BG, PAL_ICON, PAL_ON_ACCENT, PAL_STROKE, PAL_SUBTLE, PAL_TEXT as FG};

    let bg = CreateSolidBrush(BG);
    let pen = CreatePen(PS_SOLID, 1, PAL_STROKE);
    let ob = SelectObject(dc, bg);
    let op = SelectObject(dc, pen);
    let rad = s(8.0);
    RoundRect(dc, l.bar.left, l.bar.top, l.bar.right, l.bar.bottom, rad, rad);
    SelectObject(dc, ob);
    SelectObject(dc, op);
    DeleteObject(bg);
    DeleteObject(pen);

    let lw = s(2.0);
    for (b, r) in &l.buttons {
        let inner = RECT { left: r.left + s(2.0), top: r.top + s(2.0), right: r.right - s(2.0), bottom: r.bottom - s(2.0) };
        let active = if look.picking { *b == if look.text { Btn::Text } else { Btn::Select } } else { *b == Btn::Tool(look.tool) };
        // Outil actif : fond ACCENT_SOFT bordé d'ambre. Seul « Capturer » garde l'aplat ambre.
        if active {
            fill(dc, &inner, PAL_ACCENT_SOFT);
            let br = CreateSolidBrush(ACCENT);
            FrameRect(dc, &inner, br);
            DeleteObject(br);
        } else if look.hover == Some(*b) {
            fill(dc, &inner, PAL_STROKE);
        }
        let m = s(9.0);
        let (x0, y0, x1, y1) = (r.left + m, r.top + m, r.right - m, r.bottom - m);
        let fg = if active { ACCENT } else if *b == Btn::Undo && !look.can_undo { PAL_SUBTLE } else { FG };
        match b {
            Btn::Select => {
                // Coins de viseur, comme l'icône de l'app.
                let l = s(5.0);
                with_pen(dc, fg, lw, || {
                    for (x, y, dx, dy) in [(x0, y0, 1, 1), (x1, y0, -1, 1), (x0, y1, 1, -1), (x1, y1, -1, -1)] {
                        MoveToEx(dc, x + dx * l, y, null_mut());
                        LineTo(dc, x, y);
                        LineTo(dc, x, y + dy * l);
                    }
                });
            }
            Btn::Text => {
                // Coins de viseur autour de lignes de texte.
                let l = s(4.0);
                with_pen(dc, fg, lw, || {
                    for (x, y, dx, dy) in [(x0, y0, 1, 1), (x1, y0, -1, 1), (x0, y1, 1, -1), (x1, y1, -1, -1)] {
                        MoveToEx(dc, x + dx * l, y, null_mut());
                        LineTo(dc, x, y);
                        LineTo(dc, x, y + dy * l);
                    }
                });
                let lt = s(2.0).max(1);
                let (ix, iw) = (x0 + s(4.0), x1 - x0 - s(8.0));
                for (i, frac) in [1.0f32, 0.7, 0.85].iter().enumerate() {
                    let y = y0 + s(5.0) + i as i32 * s(4.0);
                    fill(dc, &RECT { left: ix, top: y, right: ix + (iw as f32 * frac) as i32, bottom: y + lt }, fg);
                }
            }
            Btn::Tool(Tool::Rect) => with_pen(dc, fg, lw, || {
                Rectangle(dc, x0, y0 + s(2.0), x1, y1 - s(2.0));
            }),
            Btn::Tool(Tool::Arrow) => with_pen(dc, fg, lw, || {
                MoveToEx(dc, x0, y1, null_mut());
                LineTo(dc, x1, y0);
                MoveToEx(dc, x1 - s(7.0), y0, null_mut());
                LineTo(dc, x1, y0);
                LineTo(dc, x1, y0 + s(7.0));
            }),
            Btn::Tool(Tool::Pen) => with_pen(dc, fg, lw, || {
                let w = (x1 - x0) as f32;
                let pts: Vec<POINT> = (0..=12)
                    .map(|i| {
                        let t = i as f32 / 12.0;
                        POINT {
                            x: x0 + (w * t) as i32,
                            y: (y0 + y1) / 2 + ((t * 6.28).sin() * (y1 - y0) as f32 * 0.35) as i32,
                        }
                    })
                    .collect();
                Polyline(dc, pts.as_ptr(), pts.len() as i32);
            }),
            Btn::Tool(Tool::Text) => {
                let font = make_font(s(18.0), FW_BOLD as i32, "Segoe UI");
                let of = SelectObject(dc, font);
                SetBkMode(dc, TRANSPARENT as _);
                SetTextColor(dc, fg);
                let mut t = wide("T");
                let mut rr = *r;
                DrawTextW(dc, t.as_mut_ptr(), -1, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                SelectObject(dc, of);
                DeleteObject(font);
            }
            Btn::Tool(Tool::Highlight) => {
                // Pictogramme monochrome comme les autres outils (plus de jaune à côté de l'ambre).
                fill(dc, &RECT { left: x0, top: y0 + s(4.0), right: x1, bottom: y1 - s(4.0) }, fg);
            }
            Btn::Tool(Tool::Blur) => {
                let n = 3;
                let cw = (x1 - x0) / n;
                for i in 0..n {
                    for j in 0..n {
                        let c = if (i + j) % 2 == 0 { fg } else { PAL_SUBTLE };
                        fill(dc, &RECT { left: x0 + i * cw, top: y0 + j * cw, right: x0 + (i + 1) * cw, bottom: y0 + (j + 1) * cw }, c);
                    }
                }
            }
            Btn::Color => {
                let sw = RECT { left: x0, top: y0, right: x1, bottom: y1 };
                fill(dc, &sw, PAL_ICON);
                fill(dc, &RECT { left: x0 + 1, top: y0 + 1, right: x1 - 1, bottom: y1 - 1 }, look.color);
            }
            // Glyphes de Segoe MDL2 Assets, la police d'icônes de Windows (comme le reste de l'app).
            Btn::Undo => glyph(dc, r, "\u{E7A7}", fg, s(16.0)),
            Btn::Cancel => glyph(dc, r, "\u{E711}", fg, s(14.0)),
            Btn::Ok => {
                fill(dc, &inner, ACCENT);
                glyph(dc, r, "\u{E73E}", PAL_ON_ACCENT, s(16.0));
            }
        }
    }

    // Info-bulle de l'élément survolé.
    if let Some(h) = look.hover {
        let font = make_font(s(13.0), FW_NORMAL as i32, "Segoe UI");
        let of = SelectObject(dc, font);
        let text: Vec<u16> = crate::i18n::tr(h.label()).encode_utf16().collect();
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut sz);
        let pad = s(6.0);
        let x = l.bar.left;
        let y = l.bar.bottom + s(4.0);
        let r = RECT { left: x, top: y, right: x + sz.cx + pad * 2, bottom: y + sz.cy + pad };
        fill(dc, &r, BG);
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, FG);
        TextOutW(dc, x + pad, y + pad / 2, text.as_ptr(), text.len() as i32);
        SelectObject(dc, of);
        DeleteObject(font);
    }
}
