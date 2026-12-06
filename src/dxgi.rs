//! Capture via DXGI Desktop Duplication : lit directement l'image composée par le GPU.
//! Contrairement à la capture GDI classique (écran noir), elle fonctionne avec la
//! plupart des jeux en plein écran ou fenêtrés (DirectX, Vulkan, OpenGL).
//! Les ressources GPU ne sont créées que pendant la capture : rien ne reste en mémoire.

use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

/// Une sortie (moniteur) capturée : pixels BGRA, haut en bas, déjà remis à l'endroit.
pub struct Shot {
    pub rect: RECT, // coordonnées bureau
    pub w: i32,
    pub h: i32,
    pub px: Vec<u8>,
}

/// Capture chaque moniteur. Renvoie les captures réussies et les zones en échec.
pub fn grab_outputs() -> (Vec<Shot>, Vec<RECT>) {
    let mut shots = Vec::new();
    let mut failed = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return (shots, failed) };
        let mut ai = 0;
        while let Ok(adapter) = factory.EnumAdapters1(ai) {
            ai += 1;
            let mut outputs = Vec::new();
            let mut oi = 0;
            while let Ok(out) = adapter.EnumOutputs(oi) {
                oi += 1;
                if let Ok(desc) = out.GetDesc() {
                    if desc.AttachedToDesktop.as_bool() {
                        outputs.push((out, desc));
                    }
                }
            }
            if outputs.is_empty() {
                continue;
            }
            let mut device = None;
            let mut ctx = None;
            let ok = D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
            .is_ok();
            for (out, desc) in outputs {
                let shot = match (ok, &device, &ctx) {
                    (true, Some(d), Some(c)) => grab_one(d, c, &out, &desc),
                    _ => None,
                };
                match shot {
                    Some(s) => shots.push(s),
                    None => failed.push(desc.DesktopCoordinates),
                }
            }
        }
    }
    (shots, failed)
}

unsafe fn grab_one(device: &ID3D11Device, ctx: &ID3D11DeviceContext, out: &IDXGIOutput, desc: &DXGI_OUTPUT_DESC) -> Option<Shot> {
    let out1: IDXGIOutput1 = out.cast().ok()?;
    let dup = out1.DuplicateOutput(device).ok()?;
    let mut result: Option<Shot> = None;
    // La première image peut être vide sur certains pilotes : quelques essais rapides.
    for attempt in 0..3 {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        let timeout = if attempt == 0 { 300 } else { 60 };
        if dup.AcquireNextFrame(timeout, &mut info, &mut res).is_err() {
            break; // pas de nouvelle image : on garde ce qu'on a
        }
        let shot = res.and_then(|r| r.cast::<ID3D11Texture2D>().ok()).and_then(|tex| read_texture(device, ctx, &tex, desc));
        let _ = dup.ReleaseFrame();
        if shot.is_some() {
            result = shot;
        }
        if result.is_some() && info.LastPresentTime != 0 {
            break;
        }
    }
    result
}

unsafe fn read_texture(device: &ID3D11Device, ctx: &ID3D11DeviceContext, tex: &ID3D11Texture2D, desc: &DXGI_OUTPUT_DESC) -> Option<Shot> {
    let mut td = D3D11_TEXTURE2D_DESC::default();
    tex.GetDesc(&mut td);
    if td.Format != DXGI_FORMAT_B8G8R8A8_UNORM {
        return None;
    }
    let sd = D3D11_TEXTURE2D_DESC {
        Width: td.Width,
        Height: td.Height,
        MipLevels: 1,
        ArraySize: 1,
        Format: td.Format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_STAGING,
        BindFlags: 0,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        MiscFlags: 0,
    };
    let mut staging = None;
    device.CreateTexture2D(&sd, None, Some(&mut staging)).ok()?;
    let staging = staging?;
    ctx.CopyResource(&staging, tex);
    let mut map = D3D11_MAPPED_SUBRESOURCE::default();
    ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).ok()?;

    let (sw, sh) = (td.Width as usize, td.Height as usize);
    let pitch = map.RowPitch as usize;
    let src = std::slice::from_raw_parts(map.pData as *const u8, pitch * sh);
    let rot = desc.Rotation;
    let (dw, dh) = if rot == DXGI_MODE_ROTATION_ROTATE90 || rot == DXGI_MODE_ROTATION_ROTATE270 { (sh, sw) } else { (sw, sh) };
    let mut px = vec![0u8; dw * dh * 4];
    if rot == DXGI_MODE_ROTATION_IDENTITY || rot == DXGI_MODE_ROTATION_UNSPECIFIED {
        for y in 0..sh {
            px[y * sw * 4..(y + 1) * sw * 4].copy_from_slice(&src[y * pitch..y * pitch + sw * 4]);
        }
    } else {
        for y in 0..sh {
            for x in 0..sw {
                let (dx, dy) = match rot {
                    DXGI_MODE_ROTATION_ROTATE90 => (sh - 1 - y, x),
                    DXGI_MODE_ROTATION_ROTATE180 => (sw - 1 - x, sh - 1 - y),
                    _ => (y, sw - 1 - x), // ROTATE270
                };
                let s = y * pitch + x * 4;
                let d = (dy * dw + dx) * 4;
                px[d..d + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
    }
    ctx.Unmap(&staging, 0);
    for a in px.iter_mut().skip(3).step_by(4) {
        *a = 255;
    }
    Some(Shot { rect: desc.DesktopCoordinates, w: dw as i32, h: dh as i32, px })
}
