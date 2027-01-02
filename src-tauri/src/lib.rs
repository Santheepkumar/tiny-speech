pub mod asr;
pub mod audio;
pub mod history;
pub mod hotkey;
pub mod paste;
pub mod platform;
pub mod state;

use asr::{compute_finalize_progress, ensure_uncompressed_model, AsrEngine, SessionTranscript};
use audio::{list_input_devices, start_capture, AudioCaptureHandle};
use history::{AppSettings, AppStore, HistoryEntry};
use hotkey::{spawn_global_hotkey_listener, validate_shortcut};
use paste::{
    check_accessibility_permission, deliver_transcription, frontmost_app_info, log_paste_diag,
    request_accessibility_permission, FrontmostAppInfo,
};
use state::{DictationState, DictationStateMachine};

use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

pub(crate) enum AudioMsg {
    Samples(Vec<f32>),
    Stop,
}

#[derive(Clone, Serialize)]
struct PillStatePayload {
    state: DictationState,
    partial: String,
    error: Option<String>,
    progress: Option<u8>,
}

#[derive(Clone, Serialize)]
struct AudioLevelPayload {
    rms: f32,
}

#[derive(Clone, Serialize)]
pub struct RuntimeStatus {
    pub model_ready: bool,
    pub model_error: Option<String>,
    pub accessibility_granted: bool,
    pub supported_langs: Vec<String>,
    pub platform: String,
    pub auto_paste_supported: bool,
    pub model_loaded: bool,
}

pub struct AppRuntime {
    pub store: Mutex<AppStore>,
    pub store_path: PathBuf,
    pub data_dir: PathBuf,
    pub resource_dir: PathBuf,
    pub sm: Mutex<DictationStateMachine>,
    pub shortcut_mask: Arc<AtomicU64>,
    pub engine: Mutex<Option<Arc<AsrEngine>>>,
    pub models_verified: AtomicBool,
    pub supported_langs: Mutex<Vec<String>>,
    pub model_error: Mutex<Option<String>>,
    pub idle_generation: AtomicU64,
    pub capture: Mutex<Option<AudioCaptureHandle>>,
    pub(crate) audio_tx: Mutex<Option<Sender<AudioMsg>>>,
    pub start_app: Mutex<Option<FrontmostAppInfo>>,
    pub pill_visible: AtomicBool,
}

/// Compute physical `(x, y)` coordinates for the bottom-center pill on any monitor/DPI.
pub fn compute_pill_position(
    pos_x: i32,
    pos_y: i32,
    width: u32,
    height: u32,
    scale_factor: f64,
) -> (i32, i32) {
    let scale = if scale_factor.is_finite() && scale_factor >= 1.0 {
        scale_factor
    } else {
        1.0
    };
    let pill_w = (280.0 * scale).round() as i32;
    let pill_h = (60.0 * scale).round() as i32;
    let margin = (84.0 * scale).round() as i32;

    let x = pos_x + (((width as i32) - pill_w) / 2).max(0);
    let y = pos_y + ((height as i32) - pill_h - margin).max(0);
    (x, y)
}

fn emit_pill_state(app: &AppHandle, state: DictationState, partial: String, error: Option<String>) {
    emit_pill_state_progress(app, state, partial, error, None);
}

fn emit_pill_state_progress(
    app: &AppHandle,
    state: DictationState,
    partial: String,
    error: Option<String>,
    progress: Option<u8>,
) {
    let _ = app.emit(
        "dictation:state",
        PillStatePayload {
            state,
            partial,
            error,
            progress,
        },
    );
    let should_show = matches!(state, DictationState::Listening | DictationState::Transcribing);
    let rt = app.state::<AppRuntime>();
    let was_visible = rt.pill_visible.swap(should_show, Ordering::SeqCst);
    if was_visible == should_show {
        return;
    }

    if let Some(pill) = app.get_webview_window("pill") {
        if should_show {
            position_pill_bottom_center(&pill);
        }
        platform::set_overlay_visible(app, &pill, should_show);
    }
}

fn position_pill_bottom_center(pill: &tauri::WebviewWindow) {
    if let Ok(Some(monitor)) = pill.current_monitor() {
        let pos = monitor.position();
        let size = monitor.size();
        let (x, y) = compute_pill_position(
            pos.x,
            pos.y,
            size.width,
            size.height,
            monitor.scale_factor(),
        );
        let _ = pill.set_position(PhysicalPosition::new(x, y));
    }
}

fn open_settings_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    if let Ok(w) = tauri::WebviewWindowBuilder::new(
        app,
        "main",
        tauri::WebviewUrl::App("index.html".into()),
    )
    .title("TinySpeech")
    .inner_size(520.0, 620.0)
    .resizable(false)
    .center()
    .skip_taskbar(true)
    .build()
    {
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn schedule_idle_model_unload(app: &AppHandle) {
    let rt = app.state::<AppRuntime>();
    let gen = rt.idle_generation.fetch_add(1, Ordering::SeqCst) + 1;
    let minutes = { rt.store.lock().unwrap().settings.idle_unload_minutes };
    if minutes == 0 {
        return;
    }

    let app_c = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs((minutes as u64) * 60)).await;
        let rt = app_c.state::<AppRuntime>();
        if rt.idle_generation.load(Ordering::SeqCst) != gen {
            return;
        }
        if rt.sm.lock().unwrap().state() != DictationState::Idle {
            return;
        }
        let dropped = rt.engine.lock().unwrap().take().is_some();
        if dropped {
            log_paste_diag("[power] unloaded idle TinyASR engine to save memory/energy");
            let _ = app_c.emit("runtime:status", ());
        }
    });
}

fn load_engine_from_runtime(app: &AppHandle) -> Result<Arc<AsrEngine>, String> {
    let rt = app.state::<AppRuntime>();
    if let Some(existing) = rt.engine.lock().unwrap().clone() {
        return Ok(existing);
    }

    let gz_asr = rt.resource_dir.join("resources/models/en-ru-uk.tzf.gz");
    let gz_vad = rt.resource_dir.join("resources/models/silero_vad.onnx.gz");
    let out_asr = rt.data_dir.join("models/en-ru-uk.tzf");
    let out_vad = rt.data_dir.join("models/silero_vad.onnx");

    let asr_path = ensure_uncompressed_model(&gz_asr, &out_asr)?;
    let vad_path = ensure_uncompressed_model(&gz_vad, &out_vad)?;
    let engine = Arc::new(AsrEngine::load_from_paths(&asr_path, &vad_path)?);
    let langs = engine.supported_langs();
    *rt.supported_langs.lock().unwrap() = langs;
    *rt.engine.lock().unwrap() = Some(Arc::clone(&engine));
    *rt.model_error.lock().unwrap() = None;
    rt.models_verified.store(true, Ordering::SeqCst);
    let _ = app.emit("runtime:status", ());
    Ok(engine)
}

fn begin_dictation(app: &AppHandle) {
    let runtime = app.state::<AppRuntime>();
    runtime.idle_generation.fetch_add(1, Ordering::SeqCst);

    let (mode, mic, lang) = {
        let store = runtime.store.lock().unwrap();
        (
            store.settings.mode,
            store.settings.mic_device.clone(),
            store.settings.language.clone(),
        )
    };

    let engine = { runtime.engine.lock().unwrap().clone() };
    let models_verified = runtime.models_verified.load(Ordering::SeqCst);

    if engine.is_none() && !models_verified {
        emit_pill_state(
            app,
            DictationState::Idle,
            String::new(),
            Some("TinyASR model is still loading...".to_string()),
        );
        return;
    }

    let session_id = {
        let mut sm = runtime.sm.lock().unwrap();
        let action = sm.on_key_down(mode);
        match action {
            state::StateAction::StartRecording => sm.begin_session(),
            state::StateAction::StopAndTranscribe => {
                drop(sm);
                finish_dictation(app);
                return;
            }
            state::StateAction::NoOp => return,
        }
    };
    *runtime.start_app.lock().unwrap() = frontmost_app_info(app);

    let (tx, rx) = mpsc::channel::<AudioMsg>();
    let pending_chunks = Arc::new(AtomicUsize::new(0));
    let pending_worker = Arc::clone(&pending_chunks);
    let pending_audio = Arc::clone(&pending_chunks);
    *runtime.audio_tx.lock().unwrap() = Some(tx.clone());

    let app_for_worker = app.clone();
    std::thread::spawn(move || {
        let started = Instant::now();
        let engine = match engine {
            Some(e) => e,
            None => match load_engine_from_runtime(&app_for_worker) {
                Ok(e) => e,
                Err(err) => {
                    let rt = app_for_worker.state::<AppRuntime>();
                    let mut sm = rt.sm.lock().unwrap();
                    if sm.is_session_active(session_id) {
                        sm.finish_transcribing_session(session_id);
                        drop(sm);
                        emit_pill_state(&app_for_worker, DictationState::Idle, String::new(), Some(err));
                    }
                    return;
                }
            },
        };

        let mut session = match engine.new_session(&lang) {
            Ok(s) => s,
            Err(e) => {
                let rt = app_for_worker.state::<AppRuntime>();
                let mut sm = rt.sm.lock().unwrap();
                if sm.is_session_active(session_id) {
                    sm.finish_transcribing_session(session_id);
                    drop(sm);
                    emit_pill_state(&app_for_worker, DictationState::Idle, String::new(), Some(e));
                }
                return;
            }
        };

        let mut transcript = SessionTranscript::default();
        let mut last_partial = String::new();
        let mut drain_total: Option<usize> = None;
        let mut drain_processed: usize = 0;
        let mut last_progress: u8 = 0;
        let mut stop_started_at: Option<Instant> = None;

        while let Ok(msg) = rx.recv() {
            let (is_active, stop_req) = {
                let rt = app_for_worker.state::<AppRuntime>();
                let sm = rt.sm.lock().unwrap();
                (sm.is_session_active(session_id), sm.is_stop_requested())
            };
            if !is_active {
                return;
            }
            if stop_req && stop_started_at.is_none() {
                stop_started_at = Some(Instant::now());
            }
            match msg {
                AudioMsg::Samples(chunk) => {
                    pending_worker.fetch_sub(1, Ordering::SeqCst);
                    let events = session.push(&chunk);
                    transcript.apply(events);
                    if stop_req {
                        let total = *drain_total.get_or_insert_with(|| {
                            pending_worker.load(Ordering::SeqCst).saturating_add(1)
                        });
                        drain_processed = drain_processed.saturating_add(1);
                        let pct = compute_finalize_progress(drain_processed, total, false);
                        if pct > last_progress {
                            last_progress = pct;
                            emit_pill_state_progress(
                                &app_for_worker,
                                DictationState::Transcribing,
                                String::new(),
                                None,
                                Some(pct),
                            );
                        }
                    } else {
                        let current = transcript.current_text();
                        if current != last_partial {
                            last_partial = current.clone();
                            emit_pill_state(
                                &app_for_worker,
                                DictationState::Listening,
                                current,
                                None,
                            );
                        }
                    }
                }
                AudioMsg::Stop => break,
            }
        }

        if !app_for_worker
            .state::<AppRuntime>()
            .sm
            .lock()
            .unwrap()
            .is_session_active(session_id)
        {
            return;
        }

        let finalize_start = stop_started_at.unwrap_or_else(Instant::now);
        emit_pill_state_progress(
            &app_for_worker,
            DictationState::Transcribing,
            String::new(),
            None,
            Some(92),
        );

        transcript.apply(session.finish());
        let final_text = transcript.final_text();
        let duration_ms = started.elapsed().as_millis() as u64;
        let finalize_ms = finalize_start.elapsed().as_millis() as u64;
        let rtf = if duration_ms > 0 {
            finalize_ms as f64 / duration_ms as f64
        } else {
            0.0
        };
        log_paste_diag(&format!(
            "[perf] audio_ms={duration_ms} finalize_ms={finalize_ms} rtf={rtf:.3} chars={}",
            final_text.len()
        ));

        emit_pill_state_progress(
            &app_for_worker,
            DictationState::Transcribing,
            String::new(),
            None,
            Some(100),
        );

        let rt = app_for_worker.state::<AppRuntime>();
        if !rt.sm.lock().unwrap().is_session_active(session_id) {
            return;
        }
        let restore_cb = { rt.store.lock().unwrap().settings.restore_clipboard };

        if !final_text.trim().is_empty() {
            {
                let mut store = rt.store.lock().unwrap();
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                store.push_history(HistoryEntry {
                    id: ts.to_string(),
                    text: final_text.clone(),
                    language: lang.clone(),
                    timestamp_ms: ts,
                    duration_ms,
                });
                let _ = store.save_to_path(&rt.store_path);
            }
            let _ = app_for_worker.emit("history:updated", ());

            let start_app = rt.start_app.lock().unwrap().take();
            let app_cancel = app_for_worker.clone();
            let app_hide = app_for_worker.clone();

            rt.sm.lock().unwrap().set_pasting(true);
            let paste_res = deliver_transcription(
                &app_for_worker,
                &final_text,
                restore_cb,
                start_app.as_ref(),
                move || {
                    !app_cancel
                        .state::<AppRuntime>()
                        .sm
                        .lock()
                        .unwrap()
                        .is_session_active(session_id)
                },
                move || {
                    emit_pill_state(&app_hide, DictationState::Idle, String::new(), None);
                },
            );
            rt.sm.lock().unwrap().set_pasting(false);

            if let Err(err) = paste_res {
                let mut sm = rt.sm.lock().unwrap();
                if sm.is_session_active(session_id) {
                    sm.finish_transcribing_session(session_id);
                    drop(sm);
                    emit_pill_state(&app_for_worker, DictationState::Idle, String::new(), Some(err));
                }
                schedule_idle_model_unload(&app_for_worker);
                return;
            }
        }

        let mut sm = rt.sm.lock().unwrap();
        if sm.is_session_active(session_id) {
            sm.finish_transcribing_session(session_id);
            drop(sm);
            emit_pill_state(&app_for_worker, DictationState::Idle, String::new(), None);
        }
        schedule_idle_model_unload(&app_for_worker);
    });

    let app_for_audio = app.clone();
    let mut last_rms_emit = Instant::now();
    let mic_opt = if mic == "default" {
        None
    } else {
        Some(mic.as_str())
    };
    match start_capture(mic_opt, move |samples, rms| {
        pending_audio.fetch_add(1, Ordering::SeqCst);
        if tx.send(AudioMsg::Samples(samples.to_vec())).is_err() {
            pending_audio.fetch_sub(1, Ordering::SeqCst);
        }
        // Throttle RMS UI emissions to ~20 Hz (50ms) to minimize WebKit IPC wakeups
        if last_rms_emit.elapsed().as_millis() >= 50 {
            last_rms_emit = Instant::now();
            let _ = app_for_audio.emit("audio:level", AudioLevelPayload { rms });
        }
    }) {
        Ok(handle) => {
            *runtime.capture.lock().unwrap() = Some(handle);
            emit_pill_state(app, DictationState::Listening, String::new(), None);
        }
        Err(err) => {
            *runtime.audio_tx.lock().unwrap() = None;
            let _ = runtime.start_app.lock().unwrap().take();
            runtime.sm.lock().unwrap().finish_transcribing_session(session_id);
            emit_pill_state(app, DictationState::Idle, String::new(), Some(err));
            schedule_idle_model_unload(app);
        }
    }
}

fn finish_dictation(app: &AppHandle) {
    let runtime = app.state::<AppRuntime>();
    runtime.sm.lock().unwrap().request_stop();
    let old_capture = runtime.capture.lock().unwrap().take();
    if let Some(handle) = old_capture {
        std::thread::spawn(move || drop(handle));
    }
    emit_pill_state(app, DictationState::Transcribing, String::new(), None);
    let tx = runtime.audio_tx.lock().unwrap().take();
    if let Some(tx) = tx {
        let _ = tx.send(AudioMsg::Stop);
    }
}

#[tauri::command]
fn cancel_dictation(app: tauri::AppHandle) {
    let rt = app.state::<AppRuntime>();
    let _ = rt.sm.lock().unwrap().request_cancel();
    let old_capture = rt.capture.lock().unwrap().take();
    if let Some(handle) = old_capture {
        std::thread::spawn(move || drop(handle));
    }
    let tx = rt.audio_tx.lock().unwrap().take();
    if let Some(tx) = tx {
        let _ = tx.send(AudioMsg::Stop);
    }
    let _ = rt.start_app.lock().unwrap().take();
    emit_pill_state(&app, DictationState::Idle, String::new(), None);
    schedule_idle_model_unload(&app);
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, AppRuntime>) -> AppSettings {
    state.store.lock().unwrap().settings.clone()
}

#[tauri::command]
fn update_settings(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppRuntime>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let parsed = validate_shortcut(&settings.shortcut)?;
    state
        .shortcut_mask
        .store(parsed.to_mask().to_u64(), Ordering::SeqCst);

    {
        let mut store = state.store.lock().unwrap();
        store.settings = settings.clone();
        store.save_to_path(&state.store_path)?;
    }

    if settings.idle_unload_minutes > 0 && state.sm.lock().unwrap().state() == DictationState::Idle
    {
        schedule_idle_model_unload(&app);
    }
    Ok(settings)
}

#[tauri::command]
fn list_mics() -> Vec<String> {
    list_input_devices()
}

#[tauri::command]
fn get_history(state: tauri::State<'_, AppRuntime>) -> Vec<HistoryEntry> {
    state.store.lock().unwrap().history.clone()
}

#[tauri::command]
fn clear_history(state: tauri::State<'_, AppRuntime>) -> Result<(), String> {
    let mut store = state.store.lock().unwrap();
    store.clear_history();
    store.save_to_path(&state.store_path)
}

#[tauri::command]
fn get_runtime_status(state: tauri::State<'_, AppRuntime>) -> RuntimeStatus {
    let engine_guard = state.engine.lock().unwrap();
    let err_guard = state.model_error.lock().unwrap();
    let ds = platform::current_display_server();
    let model_loaded = engine_guard.is_some();
    let models_verified = state.models_verified.load(Ordering::SeqCst);
    let supported_langs = if let Some(e) = engine_guard.as_ref() {
        e.supported_langs()
    } else {
        state.supported_langs.lock().unwrap().clone()
    };
    RuntimeStatus {
        model_ready: model_loaded || models_verified,
        model_error: err_guard.clone(),
        accessibility_granted: check_accessibility_permission(),
        supported_langs,
        platform: ds.as_str().to_string(),
        auto_paste_supported: ds.auto_paste_supported(),
        model_loaded,
    }
}

#[tauri::command]
fn request_accessibility(app: tauri::AppHandle) -> bool {
    request_accessibility_permission(&app)
}

#[tauri::command]
fn stop_dictation(app: tauri::AppHandle) {
    let rt = app.state::<AppRuntime>();
    let mut sm = rt.sm.lock().unwrap();
    if sm.state() == DictationState::Listening {
        let _ = sm.on_key_down(state::TriggerMode::Toggle);
        drop(sm);
        finish_dictation(&app);
    }
}

fn load_bundled_models_in_background(app: AppHandle) {
    std::thread::spawn(move || {
        match load_engine_from_runtime(&app) {
            Ok(_) => {
                schedule_idle_model_unload(&app);
            }
            Err(e) => {
                let rt = app.state::<AppRuntime>();
                *rt.model_error.lock().unwrap() = Some(e);
                let _ = app.emit("runtime:status", ());
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .setup(|app| {
            #[cfg(target_os = "macos")]
            let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let data_dir = app.path().app_data_dir()?;
            let resource_dir = app.path().resource_dir()?;
            let store_path = data_dir.join("state.json");
            let store = AppStore::load_from_path(&store_path);
            let parsed_shortcut = validate_shortcut(&store.settings.shortcut)
                .unwrap_or_else(|_| validate_shortcut("Option+Space").unwrap());
            let shortcut_mask = Arc::new(AtomicU64::new(parsed_shortcut.to_mask().to_u64()));

            app.manage(AppRuntime {
                store: Mutex::new(store),
                store_path,
                data_dir,
                resource_dir,
                sm: Mutex::new(DictationStateMachine::new()),
                shortcut_mask: Arc::clone(&shortcut_mask),
                engine: Mutex::new(None),
                models_verified: AtomicBool::new(false),
                supported_langs: Mutex::new(vec!["en".to_string()]),
                model_error: Mutex::new(None),
                idle_generation: AtomicU64::new(0),
                capture: Mutex::new(None),
                audio_tx: Mutex::new(None),
                start_app: Mutex::new(None),
                pill_visible: AtomicBool::new(false),
            });

            // Build system tray
            let open_item = MenuItem::with_id(app, "open", "Settings & History", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit TinySpeech", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &quit_item])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("TinySpeech — Offline Dictation")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "open" => open_settings_window(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        open_settings_window(tray.app_handle());
                    }
                });

            #[cfg(target_os = "macos")]
            {
                if let Ok(tray_img) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png"))
                {
                    tray_builder = tray_builder.icon_templated(tray_img);
                } else if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                if let Ok(tray_img) =
                    tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
                {
                    tray_builder = tray_builder.icon(tray_img);
                } else if let Some(icon) = app.default_window_icon() {
                    tray_builder = tray_builder.icon(icon.clone());
                }
            }
            tray_builder.build(app)?;

            load_bundled_models_in_background(app.handle().clone());

            let app_down = app.handle().clone();
            let app_up = app.handle().clone();
            spawn_global_hotkey_listener(
                app.handle(),
                shortcut_mask,
                move || begin_dictation(&app_down),
                move |held_long| {
                    let rt = app_up.state::<AppRuntime>();
                    let mode = rt.store.lock().unwrap().settings.mode;
                    let action = rt.sm.lock().unwrap().on_key_up(mode, held_long);
                    if action == state::StateAction::StopAndTranscribe {
                        finish_dictation(&app_up);
                    }
                },
            );

            // Only keep Settings window open at launch if macOS Accessibility needs granting;
            // otherwise destroy it so no idle WebKit WebContent process drains battery.
            if !check_accessibility_permission() {
                open_settings_window(app.handle());
            } else if let Some(w) = app.get_webview_window("main") {
                let _ = w.close();
            }

            if let Some(pill) = app.get_webview_window("pill") {
                platform::configure_overlay_window(&pill);
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            update_settings,
            list_mics,
            get_history,
            clear_history,
            get_runtime_status,
            request_accessibility,
            stop_dictation,
            cancel_dictation
        ])
        .build(tauri::generate_context!())
        .expect("error while building TinySpeech");

    app.run(|_app, event| {
        if let tauri::RunEvent::ExitRequested { api, code, .. } = event {
            if code.is_none() {
                api.prevent_exit();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_and_negative_compute_pill_position() {
        // Primary 1920x1080 @ 1.0x
        let (x1, y1) = compute_pill_position(0, 0, 1920, 1080, 1.0);
        assert_eq!(x1, (1920 - 280) / 2);
        assert_eq!(y1, 1080 - 60 - 84);

        // Secondary offset monitor 2560x1440 @ 2.0x Retina
        let (x2, y2) = compute_pill_position(1920, -200, 2560, 1440, 2.0);
        assert_eq!(x2, 1920 + (2560 - 560) / 2);
        assert_eq!(y2, -200 + (1440 - 120 - 168));

        // Negative / degenerate dimensions clamp cleanly to monitor origin
        let (x3, y3) = compute_pill_position(100, 50, 0, 0, -2.0);
        assert_eq!(x3, 100);
        assert_eq!(y3, 50);
    }

    #[test]
    fn positive_background_only_manifest_contract() {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let plist = std::fs::read_to_string(manifest_dir.join("Info.plist")).unwrap();
        assert!(plist.contains("<key>LSUIElement</key>"));
        assert!(plist.contains("<true/>"));

        let conf_str = std::fs::read_to_string(manifest_dir.join("tauri.conf.json")).unwrap();
        let conf: serde_json::Value = serde_json::from_str(&conf_str).unwrap();
        let windows = conf["app"]["windows"].as_array().unwrap();
        assert!(windows.len() >= 2);
        for w in windows {
            assert_eq!(
                w["skipTaskbar"],
                serde_json::Value::Bool(true),
                "window {} must set skipTaskbar: true",
                w["label"]
            );
        }
    }
}
