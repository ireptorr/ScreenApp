//! Raccourcis globaux via un hook clavier bas niveau, sur un thread dédié.
//!
//! Pourquoi pas RegisterHotKey : beaucoup de jeux (entrée "raw", plein écran)
//! et l'Outil Capture de Windows 11 prennent Impr. écran avant qu'il arrive.
//! Le hook bas niveau voit la touche en premier et peut l'avaler.
//! Il tourne sur son propre thread pour toujours répondre en quelques µs,
//! même pendant qu'une capture est encodée.
//!
//! Il sert aussi à « enregistrer » un raccourci dans les paramètres :
//! la prochaine touche pressée est envoyée à la fenêtre au lieu d'être traitée.

use crate::config::Hotkey;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// wParam = 1 (zone), 2 (écran entier), 3 (GIF), 4 (fenêtre active) ; lParam = 0 (appui) ou 1 (relâchement seul).
pub const WM_HOTKEY_HIT: u32 = WM_APP + 2;
/// wParam = touche virtuelle, lParam = modificateurs (MOD_*). Envoyé en mode enregistrement.
pub const WM_KEY_RECORDED: u32 = WM_APP + 4;

static TARGET: AtomicIsize = AtomicIsize::new(0);
static RECORD_TO: AtomicIsize = AtomicIsize::new(0);
const N: usize = 4;
static KEYS: [AtomicU32; N * 2] = [const { AtomicU32::new(0) }; N * 2];
static DOWN: AtomicU32 = AtomicU32::new(0); // touche de raccourci enfoncée (anti-répétition)
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Raccourcis dans l'ordre : zone, écran entier, GIF, fenêtre active.
pub fn set(keys: [Hotkey; N]) {
    for (i, k) in keys.iter().enumerate() {
        KEYS[i * 2].store(k.mods, Relaxed);
        KEYS[i * 2 + 1].store(k.vk, Relaxed);
    }
}

/// Les deux prochaines touches iront à `hwnd` (0 pour arrêter).
pub fn record_to(hwnd: HWND) {
    RECORD_TO.store(hwnd as isize, Relaxed);
}

/// Suspend les raccourcis (pendant une capture déjà en cours, par exemple).
#[allow(dead_code)]
pub fn pause(p: bool) {
    PAUSED.store(p, Relaxed);
}

/// Démarre le thread du hook ; les déclenchements sont postés à `hwnd`.
pub fn start(hwnd: HWND) -> bool {
    TARGET.store(hwnd as isize, Relaxed);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), GetModuleHandleW(null()), 0);
        let _ = tx.send(!hook.is_null());
        if hook.is_null() {
            return;
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {}
        UnhookWindowsHookEx(hook);
    });
    rx.recv().unwrap_or(false)
}

fn pressed(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

fn current_mods() -> u32 {
    (if pressed(VK_CONTROL) { MOD_CONTROL } else { 0 })
        | (if pressed(VK_MENU) { MOD_ALT } else { 0 })
        | (if pressed(VK_SHIFT) { MOD_SHIFT } else { 0 })
}

fn is_modifier(vk: u32) -> bool {
    matches!(
        vk as u16,
        VK_CONTROL | VK_LCONTROL | VK_RCONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_LWIN | VK_RWIN
    )
}

unsafe extern "system" fn hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lp as *const KBDLLHOOKSTRUCT);
        let msg = wp as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        let injected = k.flags & LLKHF_INJECTED != 0;

        // Mode enregistrement : la touche (avec ses modificateurs) part vers les paramètres.
        let rec = RECORD_TO.load(Relaxed);
        if rec != 0 && !injected && !is_modifier(k.vkCode) {
            // Impr. écran n'envoie parfois que le relâchement : on accepte les deux.
            if is_down || (is_up && k.vkCode == VK_SNAPSHOT as u32) {
                RECORD_TO.store(0, Relaxed);
                // Le relâchement de cette touche ne doit pas lancer le raccourci qu'on vient de lui donner.
                if is_down {
                    DOWN.store(k.vkCode, Relaxed);
                }
                PostMessageW(rec as HWND, WM_KEY_RECORDED, k.vkCode as usize, current_mods() as isize);
            }
            return 1;
        }

        // Capture défilante en cours : Échap la termine, l'app qui défile ne la voit pas.
        if k.vkCode == VK_ESCAPE as u32 && crate::scroller::is_running() {
            crate::scroller::finish();
            return 1;
        }

        if !injected && !PAUSED.load(Relaxed) {
            let mods = current_mods();
            for i in 0..N {
                let (id, base) = (i + 1, i * 2);
                let (m, vk) = (KEYS[base].load(Relaxed), KEYS[base + 1].load(Relaxed));
                if vk == 0 || k.vkCode != vk || mods != m {
                    continue;
                }
                let target = TARGET.load(Relaxed) as HWND;
                if is_down {
                    if DOWN.swap(vk, Relaxed) != vk {
                        PostMessageW(target, WM_HOTKEY_HIT, id, 0);
                    }
                    return 1; // avalée : ni le jeu ni Windows ne la voient
                }
                if is_up {
                    // Certains claviers / Windows n'envoient que le relâchement d'Impr. écran.
                    if DOWN.swap(0, Relaxed) != vk {
                        PostMessageW(target, WM_HOTKEY_HIT, id, 1);
                    }
                    return 1;
                }
            }
            if is_up && DOWN.load(Relaxed) == k.vkCode {
                DOWN.store(0, Relaxed); // modificateur relâché avant la touche
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}
