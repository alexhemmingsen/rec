//! Commands the web UI calls.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use tauri_plugin_opener::OpenerExt;

use crate::ffmpeg::{self, FfmpegStatus};
use crate::history::Item;
use crate::recorder::{self, AppState};
use crate::updater::{self, UpdateInfo};
use crate::{naming, shortcut};

pub fn platform() -> &'static str {
    if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub platform: &'static str,
    pub version: String,
    pub shortcut: String,
    /// The keys that stop a recording (⌘↩ unless changed).
    pub stop_shortcut: String,
    /// The keys that turn the pen on and off while recording (⌘⇧D); `None`
    /// if the start or stop shortcut uses them.
    pub pen_shortcut: Option<&'static str>,
    pub save_dir: String,
    pub save_dir_is_default: bool,
    pub check_for_updates: bool,
    pub onboarding_complete: bool,
    pub open_at_login: bool,
    /// Pen lines stay until the recording stops, instead of fading.
    pub annotations_stay: bool,
    /// Seconds a pen line stays before it fades.
    pub annotation_delay_secs: u32,
    /// The microphone and camera buttons as you left them.
    pub microphone: bool,
    pub camera: bool,
    /// Screen Recording permission.
    pub permission: &'static str,
    pub microphone_permission: &'static str,
    pub camera_permission: &'static str,
    pub recording_supported: bool,
    pub phase: &'static str,
}

fn name(permission: rec_capture::Permission) -> &'static str {
    match permission {
        rec_capture::Permission::Granted => "granted",
        rec_capture::Permission::NotGranted => "notGranted",
        rec_capture::Permission::NotRequired => "notRequired",
    }
}

fn permission_name() -> &'static str {
    name(rec_capture::permission_status())
}

/// The microphone or the camera, as the web UI names them.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Device {
    Microphone,
    Camera,
}

impl From<Device> for rec_capture::Device {
    fn from(d: Device) -> Self {
        match d {
            Device::Microphone => rec_capture::Device::Microphone,
            Device::Camera => rec_capture::Device::Camera,
        }
    }
}

fn device_permission_name(device: rec_capture::Device) -> &'static str {
    name(rec_capture::device_permission(device))
}

fn info(app: &AppHandle) -> AppInfo {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().unwrap().clone();
    AppInfo {
        platform: platform(),
        version: app.package_info().version.to_string(),
        save_dir: recorder::save_dir(app, &settings)
            .to_string_lossy()
            .into_owned(),
        save_dir_is_default: settings.save_dir.is_none(),
        stop_shortcut: settings.effective_stop_shortcut().to_string(),
        pen_shortcut: recorder::pen_shortcut(&settings),
        annotations_stay: settings.annotations_stay,
        annotation_delay_secs: settings.effective_annotation_delay_secs(),
        microphone: settings.microphone,
        camera: settings.camera,
        shortcut: settings.shortcut,
        check_for_updates: settings.check_for_updates,
        onboarding_complete: settings.onboarding_complete,
        open_at_login: app.autolaunch().is_enabled().unwrap_or(false),
        permission: permission_name(),
        microphone_permission: device_permission_name(rec_capture::Device::Microphone),
        camera_permission: device_permission_name(rec_capture::Device::Camera),
        recording_supported: cfg!(any(target_os = "macos", windows, target_os = "linux")),
        phase: state.phase.lock().unwrap().name(),
    }
}

fn update_settings(
    app: &AppHandle,
    f: impl FnOnce(&mut crate::settings::Settings),
) -> Result<AppInfo, String> {
    let state = app.state::<AppState>();
    {
        let mut settings = state.settings.lock().unwrap();
        f(&mut settings);
        settings
            .save(&state.settings_path)
            .map_err(|e| format!("Cannot save settings: {e}"))?;
    }
    Ok(info(app))
}

#[tauri::command]
pub fn get_app_info(app: AppHandle) -> AppInfo {
    info(&app)
}

#[tauri::command]
pub fn set_shortcut(app: AppHandle, accelerator: String) -> Result<AppInfo, String> {
    let new = shortcut::parse(&accelerator)?;
    let state = app.state::<AppState>();
    let old = state.settings.lock().unwrap().shortcut.clone();
    if old == accelerator {
        return Ok(info(&app));
    }
    let gs = app.global_shortcut();
    let _ = gs.unregister(old.as_str());
    if let Err(e) = gs.register(new) {
        // Put the old one back so the app never ends up without a shortcut.
        let _ = gs.register(old.as_str());
        return Err(format!(
            "That shortcut is taken by another app or the system ({e}). Try another."
        ));
    }
    update_settings(&app, |s| s.shortcut = accelerator)
}

/// Set the keys that stop a recording (⌘↩ by default). They're only claimed
/// while recording (see `recorder::set_stop_shortcut_active`); the start
/// shortcut's keys work too, and then that shortcut both starts and stops.
#[tauri::command]
pub fn set_stop_shortcut(app: AppHandle, accelerator: String) -> Result<AppInfo, String> {
    shortcut::parse(&accelerator)?;
    update_settings(&app, |s| {
        s.stop_shortcut =
            (accelerator != crate::settings::DEFAULT_STOP_SHORTCUT).then_some(accelerator);
    })
}

/// Pause the global shortcut while the user records a new one in Settings.
#[tauri::command]
pub fn set_shortcut_suspended(app: AppHandle, suspended: bool) {
    let current = app
        .state::<AppState>()
        .settings
        .lock()
        .unwrap()
        .shortcut
        .clone();
    let gs = app.global_shortcut();
    if suspended {
        let _ = gs.unregister(current.as_str());
    } else if !gs.is_registered(current.as_str())
        && let Err(e) = gs.register(current.as_str())
    {
        log::error!("cannot re-register {current}: {e}");
    }
}

#[tauri::command]
pub async fn choose_save_dir(app: AppHandle) -> Result<AppInfo, String> {
    let current = {
        let state = app.state::<AppState>();
        let settings = state.settings.lock().unwrap();
        recorder::save_dir(&app, &settings)
    };
    let picked = app
        .dialog()
        .file()
        .set_directory(current)
        .blocking_pick_folder();
    match picked.and_then(|p| p.into_path().ok()) {
        Some(path) => update_settings(&app, |s| s.save_dir = Some(path)),
        None => Ok(info(&app)),
    }
}

#[tauri::command]
pub fn reset_save_dir(app: AppHandle) -> Result<AppInfo, String> {
    update_settings(&app, |s| s.save_dir = None)
}

#[tauri::command]
pub fn set_open_at_login(app: AppHandle, enabled: bool) -> Result<AppInfo, String> {
    let launcher = app.autolaunch();
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    result.map_err(|e| format!("Cannot change Open at login: {e}"))?;
    Ok(info(&app))
}

#[tauri::command]
pub fn set_check_for_updates(app: AppHandle, enabled: bool) -> Result<AppInfo, String> {
    update_settings(&app, |s| s.check_for_updates = enabled)
}

/// Pen lines stay until Stop (`true`) or fade after the delay. Applies from
/// the next recording.
#[tauri::command]
pub fn set_annotations_stay(app: AppHandle, stay: bool) -> Result<AppInfo, String> {
    update_settings(&app, |s| s.annotations_stay = stay)
}

/// Seconds a pen line stays before it fades, kept between 1 and 60.
#[tauri::command]
pub fn set_annotation_delay(app: AppHandle, secs: u32) -> Result<AppInfo, String> {
    update_settings(&app, |s| {
        s.annotation_delay_secs = crate::settings::clamp_annotation_delay(secs)
    })
}

#[tauri::command]
pub fn complete_onboarding(app: AppHandle) -> Result<AppInfo, String> {
    update_settings(&app, |s| s.onboarding_complete = true)
}

#[tauri::command]
pub fn permission_status() -> &'static str {
    permission_name()
}

/// "Grant access" for Screen Recording, one thing at a time (see `tcc`): if
/// Rec isn't in the list, macOS's own prompt, which adds it (its "Open
/// System Settings" goes there); if it is, System Settings at the list.
#[tauri::command]
pub fn request_screen_permission(app: AppHandle) -> &'static str {
    if rec_capture::permission_status() == rec_capture::Permission::NotGranted {
        if prompt_adds_rec(&app) {
            rec_capture::request_permission();
        } else {
            open_permission_settings(app);
        }
    }
    permission_name()
}

/// Whether "Grant access" should show macOS's prompt (Rec isn't in the
/// Screen Recording list) rather than open System Settings (it is). When
/// macOS won't say, both: the prompt adds Rec if it's missing and does
/// nothing otherwise.
fn prompt_adds_rec(app: &AppHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        use crate::tcc::{List, Listing, listing};
        let listed = listing(List::ScreenRecording);
        log::info!("grant access for Screen Recording: Rec in the list: {listed:?}");
        match listed {
            Some(Listing::Missing) => true,
            Some(Listing::On | Listing::Off) => false,
            None => {
                open_permission_settings(app.clone());
                true
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        false
    }
}

#[tauri::command]
pub fn open_permission_settings(app: AppHandle) {
    if cfg!(target_os = "macos") {
        let url = "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture";
        if let Err(e) = app.opener().open_url(url, None::<&str>) {
            log::error!("cannot open System Settings: {e}");
        }
    }
}

/// Microphone or camera permission.
#[tauri::command]
pub fn device_permission(device: Device) -> &'static str {
    device_permission_name(device.into())
}

/// "Grant access" for the microphone or camera: macOS's own prompt the first
/// time (this waits for your answer); once you've said no, System Settings at
/// that list, the only place it can change.
#[tauri::command]
pub async fn request_device_permission(app: AppHandle, device: Device) -> &'static str {
    let device: rec_capture::Device = device.into();
    let asked =
        tauri::async_runtime::spawn_blocking(move || rec_capture::request_device_access(device))
            .await;
    match asked {
        Ok(Ok(())) => {}
        Ok(Err(rec_capture::CaptureError::DeviceDenied(_))) => open_device_list(&app, device),
        Ok(Err(e)) => log::warn!("asking for {device}: {e}"),
        Err(e) => log::warn!("asking for {device}: {e}"),
    }
    device_permission_name(device)
}

/// System Settings at the microphone or camera list.
#[tauri::command]
pub fn open_device_settings(app: AppHandle, device: Device) {
    open_device_list(&app, device.into());
}

fn open_device_list(app: &AppHandle, device: rec_capture::Device) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let list = match device {
        rec_capture::Device::Microphone => "Privacy_Microphone",
        rec_capture::Device::Camera => "Privacy_Camera",
    };
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{list}");
    if let Err(e) = app.opener().open_url(url, None::<&str>) {
        log::error!("cannot open System Settings: {e}");
    }
}

/// Turn the pen on or off while recording (the pen button in the Stop pill).
#[tauri::command]
pub fn set_pen(app: AppHandle, on: bool) {
    log::info!("pen {}", if on { "on" } else { "off" });
    crate::windowing::set_pen(&app, on);
}

/// Turn the microphone on or off (its button beside the Stop pill). Returns
/// whether it's on; the error says why it couldn't come on.
#[tauri::command]
pub async fn set_microphone(app: AppHandle, on: bool) -> Result<bool, String> {
    // The first time, macOS asks for permission and this waits for the answer.
    tauri::async_runtime::spawn_blocking(move || recorder::set_microphone(&app, on))
        .await
        .map_err(|e| e.to_string())?
}

/// Show or hide your camera in the recording (its button beside the Stop
/// pill).
#[tauri::command]
pub fn set_camera(app: AppHandle, on: bool) {
    recorder::set_camera(&app, on, None);
}

/// The drawing window couldn't open the camera: the button goes off and
/// says why.
#[tauri::command]
pub fn camera_failed(app: AppHandle, reason: String) {
    recorder::set_camera(&app, false, Some(reason));
}

#[tauri::command]
pub fn relaunch(app: AppHandle) {
    app.restart();
}

/// Onboarding, once Screen Recording is on: record a 16×16 corner of the
/// screen for a moment and throw it away. Since macOS 15, an app's first
/// recording without Apple's window picker brings up macOS's "bypass the
/// system private window picker" prompt; this puts it in onboarding instead
/// of in (and on top of) your first real recording.
#[tauri::command]
pub async fn warm_up_capture() {
    if !cfg!(target_os = "macos")
        || rec_capture::permission_status() != rec_capture::Permission::Granted
    {
        return;
    }
    let _ = tauri::async_runtime::spawn_blocking(|| {
        let displays = rec_capture::displays();
        let Some(display) = displays.iter().find(|d| d.is_main).or(displays.first()) else {
            return;
        };
        let request = rec_capture::RecordRequest {
            display_id: display.id,
            region: rec_capture::Rect::new(0.0, 0.0, 16.0, 16.0),
            output: std::env::temp_dir().join("rec-warm-up.mp4"),
            fps: 30,
            show_cursor: false,
            exclude: None,
            include_windows: Vec::new(),
            audio: false,
        };
        match rec_capture::Recording::start(request) {
            Ok(recording) => {
                std::thread::sleep(std::time::Duration::from_millis(300));
                // Deletes the file.
                recording.cancel();
                log::info!("warm-up capture done");
            }
            Err(e) => log::warn!("warm-up capture failed: {e}"),
        }
    })
    .await;
}

#[tauri::command]
pub async fn check_ffmpeg() -> FfmpegStatus {
    tauri::async_runtime::spawn_blocking(|| ffmpeg::detect(platform()))
        .await
        .unwrap_or_else(|_| FfmpegStatus {
            found: false,
            path: None,
            install_command: ffmpeg::install_command(platform()).into(),
        })
}

/// Open a terminal that installs ffmpeg. Onboarding then checks again.
#[tauri::command]
pub async fn install_ffmpeg() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(ffmpeg::open_install_terminal)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn copy_text(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard().write_text(text).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn list_history(state: State<'_, AppState>) -> Vec<Item> {
    state.history.lock().unwrap().items()
}

fn entry_path(state: &AppState, id: &str) -> Result<std::path::PathBuf, String> {
    state
        .history
        .lock()
        .unwrap()
        .get(id)
        .map(|e| e.path.clone())
        .ok_or_else(|| "That recording is no longer in History.".to_string())
}

#[tauri::command]
pub fn copy_recording_path(app: AppHandle, id: String) -> Result<(), String> {
    let path = entry_path(&app.state::<AppState>(), &id)?;
    app.clipboard()
        .write_text(naming::clipboard_text(&path))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_recording(app: AppHandle, id: String) -> Result<(), String> {
    let path = entry_path(&app.state::<AppState>(), &id)?;
    if !path.exists() {
        return Err("The file was moved or deleted.".into());
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_recording(app: AppHandle, id: String) -> Result<(), String> {
    let path = entry_path(&app.state::<AppState>(), &id)?;
    if path.exists() {
        app.opener()
            .reveal_item_in_dir(&path)
            .map_err(|e| e.to_string())
    } else if let Some(dir) = path.parent().filter(|d| d.exists()) {
        app.opener()
            .open_path(dir.to_string_lossy(), None::<&str>)
            .map_err(|e| e.to_string())
    } else {
        Err("The folder no longer exists.".into())
    }
}

/// Delete a recording: the file goes to the Trash (recoverable), its
/// thumbnail is removed and it leaves History.
#[tauri::command]
pub fn delete_recording(app: AppHandle, id: String) -> Result<(), String> {
    let state = app.state::<AppState>();
    let entry = state.history.lock().unwrap().get(&id).cloned();
    let Some(entry) = entry else { return Ok(()) };
    if entry.path.exists() {
        trash::delete(&entry.path).map_err(|e| format!("Cannot delete the file: {e}"))?;
    }
    if let Some(thumb) = &entry.thumbnail {
        let _ = std::fs::remove_file(thumb);
    }
    state
        .history
        .lock()
        .unwrap()
        .remove(&id)
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Lets the selection overlay report what it sees, for diagnosing the flow.
#[tauri::command]
pub fn ui_log(window: tauri::WebviewWindow, message: String) {
    log::info!("[{}] {message}", window.label());
}

#[tauri::command]
pub async fn start_recording(
    app: AppHandle,
    display_id: u32,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        recorder::start_recording(
            &app,
            display_id,
            rec_capture::Rect::new(x, y, width, height),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn cancel_selection(app: AppHandle) {
    log::info!("cancel_selection from the overlay");
    recorder::cancel_selection(&app);
}

#[tauri::command]
pub async fn stop_recording(app: AppHandle) -> Result<Item, String> {
    tauri::async_runtime::spawn_blocking(move || recorder::stop_recording(&app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn pill_done(app: AppHandle) {
    recorder::pill_done(&app);
}

#[tauri::command]
pub fn recording_started_at(app: AppHandle) -> Option<i64> {
    recorder::recording_started_at(&app)
}

#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    updater::check(&app).await
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    updater::install(&app).await
}
