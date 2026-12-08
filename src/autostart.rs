//! Option « Démarrer avec Windows ».
//!
//! Le hook clavier d'une app normale ne reçoit rien quand une fenêtre lancée en administrateur
//! est au premier plan (jeu, Gestionnaire des tâches, installeur…) : c'est l'isolation UIPI de
//! Windows. ScreenApp démarre donc en administrateur, via une tâche planifiée « ScreenApp »
//! (ouverture de session, autorisations maximales). Windows ne demande l'accord (UAC) qu'une
//! fois, quand la tâche est créée ; ensuite, la tâche lance ScreenApp en administrateur sans rien
//! demander, au démarrage comme quand on relance l'app à la main. La tâche pointe vers le
//! ScreenApp.exe installé : remplacer ce fichier suffit pour mettre à jour.
//!
//! Sans droits administrateur possibles (compte standard) ou si l'accord est refusé, on garde
//! l'ancienne méthode : HKCU\...\Run, sans admin. Les deux ne coexistent jamais (double lancement).

use crate::util::wide;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TokenElevationType, TOKEN_QUERY};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject};

const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const NAME: &str = "ScreenApp";
/// Nom de la tâche planifiée.
pub const TASK: &str = "ScreenApp";
/// Tâches créées à la main avant que l'app sache le faire.
const LEGACY_TASKS: [&str; 1] = ["ScreenApp (admin)"];
const APP_KEY: &str = "Software\\ScreenApp";
const DECLINED: &str = "AdminDeclined";

/// 0 = pas encore lu, 1 = désactivé, 2 = activé.
static STATE: AtomicU8 = AtomicU8::new(0);

unsafe fn open(access: REG_SAM_FLAGS) -> Option<HKEY> {
    let mut key: HKEY = null_mut();
    (RegOpenKeyExW(HKEY_CURRENT_USER, wide(RUN).as_ptr(), 0, access, &mut key) == ERROR_SUCCESS)
        .then_some(key)
}

fn exe() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn run_value_exists() -> bool {
    unsafe {
        let Some(key) = open(KEY_QUERY_VALUE) else { return false };
        let found = RegQueryValueExW(key, wide(NAME).as_ptr(), null(), null_mut(), null_mut(), null_mut())
            == ERROR_SUCCESS;
        RegCloseKey(key);
        found
    }
}

fn set_run_value(on: bool) {
    unsafe {
        let Some(key) = open(KEY_SET_VALUE) else { return };
        if on {
            let val = wide(&format!("\"{}\" --tray", exe()));
            RegSetValueExW(key, wide(NAME).as_ptr(), 0, REG_SZ, val.as_ptr() as *const u8, (val.len() * 2) as u32);
        } else {
            RegDeleteValueW(key, wide(NAME).as_ptr());
        }
        RegDeleteValueW(key, wide("Capt").as_ptr()); // ancienne version
        RegCloseKey(key);
    }
}

/// L'utilisateur a refusé l'UAC au lancement : on ne redemande plus tout seul.
fn declined() -> bool {
    unsafe {
        let mut v: u32 = 0;
        let mut len = 4u32;
        RegGetValueW(HKEY_CURRENT_USER, wide(APP_KEY).as_ptr(), wide(DECLINED).as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as _, &mut len) == ERROR_SUCCESS && v != 0
    }
}

fn set_declined(on: bool) {
    unsafe {
        if on {
            let v: u32 = 1;
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(APP_KEY).as_ptr(), wide(DECLINED).as_ptr(), REG_DWORD, &v as *const u32 as _, 4);
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(APP_KEY).as_ptr(), wide(DECLINED).as_ptr());
        }
    }
}

/// Lit un entier du jeton de ScreenApp (élévation, type d'élévation).
unsafe fn token_u32(class: i32) -> Option<u32> {
    let mut token: HANDLE = null_mut();
    if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
        return None;
    }
    let mut v: u32 = 0;
    let mut len = 0u32;
    let ok = GetTokenInformation(token, class, &mut v as *mut u32 as _, 4, &mut len) != 0;
    CloseHandle(token);
    ok.then_some(v)
}

/// ScreenApp tourne-t-elle en administrateur ?
pub fn is_elevated() -> bool {
    unsafe { token_u32(TokenElevation).is_some_and(|v| v != 0) }
}

/// Compte administrateur avec UAC, lancé sans les droits : l'UAC peut les donner sans changer
/// de compte (un compte standard devrait taper le mot de passe d'un autre compte, dont les
/// réglages et le dossier ne sont pas les siens : on ne le propose pas).
pub fn can_elevate() -> bool {
    const TOKEN_ELEVATION_TYPE_LIMITED: u32 = 3;
    unsafe { token_u32(TokenElevationType) == Some(TOKEN_ELEVATION_TYPE_LIMITED) }
}

// ----- Tâche planifiée -----

mod task {
    use windows::core::{BSTR, VARIANT};
    use windows::Win32::System::Com::*;
    use windows::Win32::System::TaskScheduler::*;

    /// COM reste initialisé sur le fil (jamais CoUninitialize) : relâcher une interface après
    /// CoUninitialize appellerait une DLL déchargée, ce qui plantait ScreenApp au lancement.
    struct Com;

    fn root() -> Option<(ITaskFolder, Com)> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let com = Com;
            let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER).ok()?;
            let none = VARIANT::default();
            svc.Connect(&none, &none, &none, &none).ok()?;
            let folder = svc.GetFolder(&BSTR::from("\\")).ok()?;
            drop(svc);
            Some((folder, com))
        }
    }

    fn get(name: &str) -> Option<(IRegisteredTask, Com)> {
        let (folder, com) = root()?;
        let t = unsafe { folder.GetTask(&BSTR::from(name)) }.ok();
        drop(folder);
        Some((t?, com))
    }

    pub fn exists(name: &str) -> bool {
        get(name).is_some()
    }

    /// Programme lancé par la tâche, ou None si elle n'existe pas.
    pub fn command(name: &str) -> Option<String> {
        let (t, _com) = get(name)?;
        let xml = unsafe { t.Xml() }.ok()?.to_string();
        let a = xml.find("<Command>")? + "<Command>".len();
        let b = a + xml[a..].find("</Command>")?;
        let c = xml[a..b].trim().trim_matches('"');
        Some(c.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"))
    }

    pub fn register(name: &str, xml: &str) -> Result<(), String> {
        let (folder, _com) = root().ok_or("Planificateur de tâches indisponible")?;
        let none = VARIANT::default();
        unsafe {
            folder.RegisterTask(&BSTR::from(name), &BSTR::from(xml), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none)
        }
        .map(|_| ())
        .map_err(|e| format!("{:#010x} {}", e.code().0, e.message()))
    }

    pub fn delete(name: &str) -> Result<(), String> {
        let Some((folder, _com)) = root() else { return Err("Planificateur de tâches indisponible".into()) };
        match unsafe { folder.DeleteTask(&BSTR::from(name), 0) } {
            Ok(()) => Ok(()),
            // Tâche absente : rien à faire.
            Err(e) if e.code().0 as u32 == 0x8007_0002 => Ok(()),
            Err(e) => Err(format!("{:#010x} {}", e.code().0, e.message())),
        }
    }

    /// Lance la tâche (en administrateur, sans UAC : l'accord a été donné à sa création).
    pub fn run(name: &str) -> Result<(), String> {
        let (t, _com) = get(name).ok_or("tâche absente")?;
        unsafe { t.Run(&VARIANT::default()) }.map(|_| ()).map_err(|e| format!("{:#010x} {}", e.code().0, e.message()))
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn user_id() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    match std::env::var("USERDOMAIN") {
        Ok(d) if !d.is_empty() => format!("{d}\\{user}"),
        _ => user,
    }
}

/// Définition de la tâche : à l'ouverture de session de cet utilisateur seulement, en
/// administrateur, sans limite de durée ni arrêt sur batterie, priorité normale (7 par défaut
/// ralentirait l'app), une seule instance.
fn task_xml(exe: &str) -> String {
    let user = xml_escape(&user_id());
    let exe = xml_escape(exe);
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo><Author>ScreenApp</Author><Description>Lance ScreenApp en administrateur à l'ouverture de session, pour que ses raccourcis marchent aussi dans les applications lancées en administrateur.</Description></RegistrationInfo>
  <Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings><StopOnIdleEnd>false</StopOnIdleEnd><RestartOnIdle>false</RestartOnIdle></IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>4</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>{exe}</Command><Arguments>--tray</Arguments></Exec></Actions>
</Task>"#
    )
}

fn same_exe(a: &str, b: &str) -> bool {
    a.trim_matches('"').eq_ignore_ascii_case(b.trim_matches('"'))
}

/// Tâche présente et qui lance bien ce ScreenApp.exe.
fn task_ok() -> bool {
    task::command(TASK).is_some_and(|c| same_exe(&c, &exe()))
}

fn legacy_exists() -> bool {
    LEGACY_TASKS.iter().any(|t| task::exists(t))
}

/// Crée (ou recale sur ce .exe) la tâche, puis retire la clé Run et les anciennes tâches
/// faites à la main. Il faut être administrateur.
fn install_task() -> Result<(), String> {
    let exe = exe();
    task::register(TASK, &task_xml(&exe))?;
    set_run_value(false);
    for t in LEGACY_TASKS {
        let _ = task::delete(t);
    }
    crate::log::line(&format!("Tâche « {TASK} » créée : lancement en administrateur à l'ouverture de session ({exe})"));
    Ok(())
}

fn remove_task() -> Result<(), String> {
    task::delete(TASK)?;
    for t in LEGACY_TASKS {
        task::delete(t)?;
    }
    Ok(())
}

/// Relance ScreenApp en administrateur (une fenêtre UAC) pour `--admin-task on|off`
/// et attend la fin. Faux si l'utilisateur refuse.
fn ask_admin(mode: &str) -> bool {
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    unsafe {
        let file = wide(&exe());
        let params = wide(&format!("--admin-task {mode}"));
        let verb = wide("runas");
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.nShow = SW_HIDE;
        if ShellExecuteExW(&mut sei) == 0 || sei.hProcess.is_null() {
            crate::log::line(&format!("Droits administrateur refusés ou indisponibles (erreur {})", GetLastError()));
            return false;
        }
        WaitForSingleObject(sei.hProcess, 60_000);
        let mut code = 1u32;
        GetExitCodeProcess(sei.hProcess, &mut code);
        CloseHandle(sei.hProcess);
        code == 0
    }
}

/// `ScreenApp.exe --admin-task on|off` : lancé en administrateur par `ask_admin`.
/// Renvoie le code de sortie.
pub fn admin_task(mode: &str) -> i32 {
    let r = if mode == "off" { remove_task() } else { install_task() };
    match r {
        Ok(()) => 0,
        Err(e) => {
            crate::log::line(&format!("Tâche « {TASK} » : échec ({e})"));
            1
        }
    }
}

/// Ce que doit faire ScreenApp au lancement.
pub enum Launch {
    /// Continuer normalement dans ce processus.
    Here,
    /// Passer la main à la tâche planifiée, qui relance ScreenApp en administrateur.
    ViaTask,
}

/// Appelé à chaque lancement normal, avant toute fenêtre. Demande l'UAC au plus une fois
/// (ou jamais si l'app tourne déjà en administrateur).
pub fn on_launch() -> Launch {
    let run = run_value_exists();
    let cmd = task::command(TASK);
    let ok = cmd.as_deref().is_some_and(|c| same_exe(c, &exe()));
    let legacy = legacy_exists();
    let wanted = run || cmd.is_some() || legacy;
    STATE.store(if wanted { 2 } else { 1 }, Relaxed);
    if !wanted {
        return Launch::Here;
    }
    if is_elevated() {
        if !ok || run || legacy {
            if let Err(e) = install_task() {
                crate::log::line(&format!("Tâche « {TASK} » impossible à créer ({e}), démarrage classique gardé"));
                if !ok {
                    set_run_value(true);
                }
            }
        }
        return Launch::Here;
    }
    if ok {
        set_run_value(false); // sinon double lancement à l'ouverture de session
        return Launch::ViaTask;
    }
    if can_elevate() && !declined() {
        crate::log::line("Demande des droits administrateur (une seule fois) pour le démarrage avec Windows");
        if ask_admin("on") && task_ok() {
            return Launch::ViaTask;
        }
        set_declined(true);
    }
    Launch::Here
}

/// Passe la main à la tâche. Faux si elle n'a pas pu être lancée.
pub fn run_task() -> bool {
    match task::run(TASK) {
        Ok(()) => true,
        Err(e) => {
            crate::log::line(&format!("Tâche « {TASK} » impossible à lancer ({e})"));
            false
        }
    }
}

pub fn is_enabled() -> bool {
    match STATE.load(Relaxed) {
        0 => {
            let on = run_value_exists() || task::exists(TASK) || legacy_exists();
            STATE.store(if on { 2 } else { 1 }, Relaxed);
            on
        }
        s => s == 2,
    }
}

/// Interrupteur des réglages. Activer en administrateur passe par la tâche (UAC si besoin,
/// puisque l'utilisateur le demande), sinon par la clé Run.
pub fn set_enabled(on: bool) {
    if on {
        set_declined(false);
        let done = if is_elevated() {
            install_task().map_err(|e| crate::log::line(&format!("Tâche « {TASK} » : échec ({e})"))).is_ok()
        } else {
            can_elevate() && ask_admin("on") && task_ok()
        };
        if !done {
            set_run_value(true);
        }
    } else {
        set_run_value(false);
        if (task::exists(TASK) || legacy_exists()) && remove_task().is_err() && !is_elevated() && can_elevate() {
            ask_admin("off");
        }
    }
    STATE.store(0, Relaxed);
}

/// Pour l'auto-test : crée la tâche, vérifie qu'elle pointe vers ce .exe, puis remet tout
/// comme avant. (Réussite, détail.)
pub fn selftest() -> (bool, String) {
    if !is_elevated() {
        return (true, "non testé : pas administrateur".into());
    }
    let before = task::command(TASK);
    let run_before = run_value_exists();
    let r = task::register(TASK, &task_xml(&exe()));
    let cmd = task::command(TASK);
    let ok = r.is_ok() && cmd.as_deref().is_some_and(|c| same_exe(c, &exe()));
    let detail = match (&r, &cmd) {
        (Err(e), _) => format!("création refusée ({e})"),
        (Ok(()), Some(c)) => format!("lance {c}"),
        (Ok(()), None) => "tâche introuvable après création".into(),
    };
    match &before {
        Some(c) => { let _ = task::register(TASK, &task_xml(c)); }
        None => { let _ = task::delete(TASK); }
    }
    let gone = before.is_some() || !task::exists(TASK);
    if run_before {
        set_run_value(true);
    }
    STATE.store(0, Relaxed);
    (ok && gone, if gone { detail } else { format!("{detail} ; suppression ratée") })
}

/// Réglage Windows 11 « Utiliser Impr. écran pour ouvrir l'Outil Capture ».
/// Absent = activé par défaut sur 24H2.
pub fn snipping_on_printscreen() -> bool {
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide("Control Panel\\Keyboard").as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != ERROR_SUCCESS {
            return true;
        }
        let mut v: u32 = 1;
        let mut len = 4u32;
        let r = RegQueryValueExW(key, wide("PrintScreenKeyForSnippingEnabled").as_ptr(), null(), null_mut(), &mut v as *mut u32 as *mut u8, &mut len);
        RegCloseKey(key);
        r != ERROR_SUCCESS || v != 0
    }
}

pub fn set_snipping_on_printscreen(on: bool) {
    unsafe {
        let mut key: HKEY = null_mut();
        if RegOpenKeyExW(HKEY_CURRENT_USER, wide("Control Panel\\Keyboard").as_ptr(), 0, KEY_SET_VALUE, &mut key) != ERROR_SUCCESS {
            return;
        }
        let v: u32 = on as u32;
        RegSetValueExW(key, wide("PrintScreenKeyForSnippingEnabled").as_ptr(), 0, REG_DWORD, &v as *const u32 as *const u8, 4);
        RegCloseKey(key);
    }
}
