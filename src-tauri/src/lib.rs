pub mod asr;
pub mod audio;
pub mod history;
pub mod hotkey;
pub mod paste;
pub mod state;

use asr::{compute_finalize_progress, ensure_uncompressed_model, AsrEngine, SessionTranscript};
use audio::{list_input_devices, start_capture, AudioCaptureHandle};
use history::{AppSettings, AppStore, HistoryEntry};
use hotkey::{spawn_global_hotkey_listener, validate_shortcut, ParsedShortcut};
use paste::{
    check_accessibility_permission, deliver_transcription, frontmost_app_info, log_paste_diag,
    request_accessibility_permission, FrontmostAppInfo,
};
use state::{DictationState, DictationStateMachine};

use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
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
}

pub struct AppRuntime {
    pub store: Mutex<AppStore>,
    pub store_path: PathBuf,
    pub data_dir: PathBuf,
    pub resource_dir: PathBuf,
    pub sm: Mutex<DictationStateMachine>,
    pub shortcut: Arc<Mutex<ParsedShortcut>>,
    pub engine: Mutex<Option<Arc<AsrEngine>>>,
    pub model_error: Mutex<Option<String>>,
    pub capture: Mutex<Option<AudioCaptureHandle>>,
    pub(crate) audio_tx: Mutex<Option<Sender<AudioMsg>>>,
    pub start_app: Mutex<Option<FrontmostAppInfo>>,
    pub pill_visible: AtomicBool,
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
            #[cfg(target_os = "macos")]
            set_pill_visible_macos(app, &pill, true);
            #[cfg(not(target_os = "macos"))]
            let _ = pill.show();
        } else {
            #[cfg(target_os = "macos")]
            set_pill_visible_macos(app, &pill, false);
            #[cfg(not(target_os = "macos"))]
            let _ = pill.hide();
        }
    }
}

#[cfg(target_os = "macos")]
fn set_pill_visible_macos(app: &AppHandle, pill: &tauri::WebviewWindow, visible: bool) {
    if let Ok(ns_win) = pill.ns_window() {
        let win_addr = ns_win as usize;
        let _ = app.run_on_main_thread(move || {
            use std::ffi::c_void;
            extern "C" {
                fn sel_registerName(name: *const std::ffi::c_char) -> *mut c_void;
                fn objc_msgSend();
            }
            unsafe {
                let ptr = win_addr as *mut c_void;
                if visible {
                    let send_0: unsafe extern "C" fn(*mut c_void, *mut c_void) =
                        std::mem::transmute(objc_msgSend as *const c_void);
                    send_0(ptr, sel_registerName(c"orderFrontRegardless".as_ptr()));
                } else {
                    let send_1: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
                        std::mem::transmute(objc_msgSend as *const c_void);
                    send_1(ptr, sel_registerName(c"orderOut:".as_ptr()), std::ptr::null_mut());
                }
            }
        });
    }
}

fn position_pill_bottom_center(pill: &tauri::WebviewWindow) {
    if let Ok(Some(monitor)) = pill.current_monitor() {
        let size = monitor.size();
        let pill_w = 280i32;
        let pill_h = 60i32;
        let x = ((size.width as i32) - pill_w) / 2;
        let y = (size.height as i32) - pill_h - 84;
        let _ = pill.set_position(PhysicalPosition::new(x.max(0), y.max(0)));
    }
}

fn begin_dictation(app: &AppHandle) {
    let runtime = app.state::<AppRuntime>();
    let (mode, mic, lang) = {
        let store = runtime.store.lock().unwrap();
        (
            store.settings.mode,
            store.settings.mic_device.clone(),
            store.settings.language.clone(),
        )
    };

    let engine = {
        let guard = runtime.engine.lock().unwrap();
        guard.clone()
    };

    let Some(engine) = engine else {
        emit_pill_state(
            app,
            DictationState::Idle,
            String::new(),
            Some("TinyASR model is still loading...".to_string()),
        );
        return;
    };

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

        // Check cancellation before expensive final full-context re-decode
        if !app_for_worker.state::<AppRuntime>().sm.lock().unwrap().is_session_active(session_id) {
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

        // Finalize with full-context re-decode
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
                return;
            }
        }

        let mut sm = rt.sm.lock().unwrap();
        if sm.is_session_active(session_id) {
            sm.finish_transcribing_session(session_id);
            drop(sm);
            emit_pill_state(&app_for_worker, DictationState::Idle, String::new(), None);
        }
    });

    let app_for_audio = app.clone();
    let mut last_rms_emit = Instant::now();
    let mic_opt = if mic == "default" { None } else { Some(mic.as_str()) };
    match start_capture(mic_opt, move |samples, rms| {
        pending_audio.fetch_add(1, Ordering::SeqCst);
        if tx.send(AudioMsg::Samples(samples.to_vec())).is_err() {
            pending_audio.fetch_sub(1, Ordering::SeqCst);
        }
        if last_rms_emit.elapsed().as_millis() >= 33 {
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
            runtime.sm.lock().unwrap().finish_transcribing();
            emit_pill_state(app, DictationState::Idle, String::new(), Some(err));
        }
    }
}

fn finish_dictation(app: &AppHandle) {
    let runtime = app.state::<AppRuntime>();
    runtime.sm.lock().unwrap().request_stop();
    // Drop cpal::Stream asynchronously so the main thread / pill UI never freezes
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
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, AppRuntime>) -> AppSettings {
    state.store.lock().unwrap().settings.clone()
}

#[tauri::command]
fn update_settings(
    state: tauri::State<'_, AppRuntime>,
    settings: AppSettings,
) -> Result<AppSettings, String> {
    let parsed = validate_shortcut(&settings.shortcut)?;
    *state.shortcut.lock().unwrap() = parsed;

    let mut store = state.store.lock().unwrap();
    store.settings = settings.clone();
    store.save_to_path(&state.store_path)?;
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
    let supported_langs = engine_guard
        .as_ref()
        .map(|e| e.supported_langs())
        .unwrap_or_default();
    RuntimeStatus {
        model_ready: engine_guard.is_some(),
        model_error: err_guard.clone(),
        accessibility_granted: check_accessibility_permission(),
        supported_langs,
    }
}

#[tauri::command]
fn request_accessibility(app: tauri::AppHandle) -> bool {
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let _ = app.run_on_main_thread(move || {
        let _ = tx.send(request_accessibility_permission());
    });
    let trusted = rx.recv().unwrap_or(false);
    #[cfg(target_os = "macos")]
    if !trusted {
        let _ = std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn();
    }
    trusted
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
        let rt = app.state::<AppRuntime>();
        let gz_asr = rt.resource_dir.join("resources/models/en-ru-uk.tzf.gz");
        let gz_vad = rt.resource_dir.join("resources/models/silero_vad.onnx.gz");
        let out_asr = rt.data_dir.join("models/en-ru-uk.tzf");
        let out_vad = rt.data_dir.join("models/silero_vad.onnx");

        let res = (|| -> Result<AsrEngine, String> {
            let asr_path = ensure_uncompressed_model(&gz_asr, &out_asr)?;
            let vad_path = ensure_uncompressed_model(&gz_vad, &out_vad)?;
            AsrEngine::load_from_paths(&asr_path, &vad_path)
        })();

        match res {
            Ok(engine) => {
                *rt.engine.lock().unwrap() = Some(Arc::new(engine));
                *rt.model_error.lock().unwrap() = None;
            }
            Err(e) => {
                *rt.model_error.lock().unwrap() = Some(e);
            }
        }
        let _ = app.emit("runtime:status", ());
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            #[cfg(target_os = "macos")]
            let _ = app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let data_dir = app.path().app_data_dir()?;
            let resource_dir = app.path().resource_dir()?;
            let store_path = data_dir.join("state.json");
            let store = AppStore::load_from_path(&store_path);
            let parsed_shortcut = validate_shortcut(&store.settings.shortcut)
                .unwrap_or_else(|_| validate_shortcut("Option+Space").unwrap());
            let shortcut_arc = Arc::new(Mutex::new(parsed_shortcut));

            app.manage(AppRuntime {
                store: Mutex::new(store),
                store_path,
                data_dir,
                resource_dir,
                sm: Mutex::new(DictationStateMachine::new()),
                shortcut: Arc::clone(&shortcut_arc),
                engine: Mutex::new(None),
                model_error: Mutex::new(None),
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
                    "open" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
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
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                });

            if let Ok(tray_img) = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-template.png")) {
                tray_builder = tray_builder.icon_templated(tray_img);
            } else if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            tray_builder.build(app)?;

            // Load TinyASR models asynchronously at startup
            load_bundled_models_in_background(app.handle().clone());

            // Global hotkey listener (Push-to-Talk + Toggle)
            let app_down = app.handle().clone();
            let app_up = app.handle().clone();
            spawn_global_hotkey_listener(
                app.handle(),
                shortcut_arc,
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

            // Show Settings window on launch if Accessibility permission isn't granted yet
            if !check_accessibility_permission() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }

            #[cfg(target_os = "macos")]
            if let Some(pill) = app.get_webview_window("pill") {
                if let Ok(ns_win) = pill.ns_window() {
                    extern "C" {
                        fn sel_registerName(name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
                        fn objc_msgSend();
                    }
                    unsafe {
                        let send_u64: unsafe extern "C" fn(
                            *mut std::ffi::c_void,
                            *mut std::ffi::c_void,
                            u64,
                        ) = std::mem::transmute(objc_msgSend as *const std::ffi::c_void);
                        // NSWindowCollectionBehaviorCanJoinAllSpaces (1) | FullScreenAuxiliary (256)
                        send_u64(
                            ns_win,
                            sel_registerName(c"setCollectionBehavior:".as_ptr()),
                            257,
                        );
                        // Floating panel level (above normal windows) without hiding on deactivate
                        let send_i64: unsafe extern "C" fn(
                            *mut std::ffi::c_void,
                            *mut std::ffi::c_void,
                            i64,
                        ) = std::mem::transmute(objc_msgSend as *const std::ffi::c_void);
                        send_i64(ns_win, sel_registerName(c"setLevel:".as_ptr()), 25);
                        let send_bool: unsafe extern "C" fn(
                            *mut std::ffi::c_void,
                            *mut std::ffi::c_void,
                            bool,
                        ) = std::mem::transmute(objc_msgSend as *const std::ffi::c_void);
                        send_bool(
                            ns_win,
                            sel_registerName(c"setHidesOnDeactivate:".as_ptr()),
                            false,
                        );
                    }
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            // Keep app alive in tray when Settings window is closed
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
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
        .run(tauri::generate_context!())
        .expect("error while running TinySpeech");
}
