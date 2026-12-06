//! Raccourcis globaux via un hook clavier bas niveau, sur un thread dédié.
//!
//! Pourquoi pas RegisterHotKey : beaucoup de jeux (entrée "raw", plein écran)
//! et l'Outil Capture de Windows 11 interceptent Impr. écran avant qu'il arrive.
//! Le hook bas niveau voit la touche en premier et peut l'avaler.
//! Il tourne sur son propre thread pour toujours répondre en quelques µs,
//! même pendant qu'une capture est encodée.

use crate::config::Hotkey;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_HOTKEY_HIT: u32 = WM_APP + 2; // wParam = 1 (zone) ou 2 (écran entier)

static TARGET: AtomicIsize = AtomicIsize::new(0);
static KEYS: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
static DOWN: AtomicU32 = AtomicU32::new(0); // touche actuellement enfoncée (anti-répétition)

pub fn set(region: Hotkey, full: Hotkey) {
    KEYS[0].store(region.mods, Relaxed);
    KEYS[1].store(region.vk, Relaxed);
    KEYS[2].store(full.mods, Relaxed);
    KEYS[3].store(full.vk, Relaxed);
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

unsafe extern "system" fn hook_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lp as *const KBDLLHOOKSTRUCT);
        let injected = k.flags & LLKHF_INJECTED != 0;
        let msg = wp as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if !injected {
            let mods = (if pressed(VK_CONTROL) { MOD_CONTROL } else { 0 })
                | (if pressed(VK_MENU) { MOD_ALT } else { 0 })
                | (if pressed(VK_SHIFT) { MOD_SHIFT } else { 0 });
            for (id, base) in [(1usize, 0usize), (2, 2)] {
                let (m, vk) = (KEYS[base].load(Relaxed), KEYS[base + 1].load(Relaxed));
                if vk == 0 || k.vkCode != vk {
                    continue;
                }
                if is_down && mods == m {
                    if DOWN.swap(vk, Relaxed) != vk {
                        PostMessageW(TARGET.load(Relaxed) as HWND, WM_HOTKEY_HIT, id, 0);
                    }
                    return 1; // avalée : ni le jeu ni Windows ne la voient
                }
                if is_up && DOWN.load(Relaxed) == vk {
                    DOWN.store(0, Relaxed);
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}
