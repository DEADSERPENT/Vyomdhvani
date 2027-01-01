use crate::output_policy::Policy;
use audio_engine::{Engine, SinkKind};
use audio_output_wasapi::{DeviceWatcher, VolumeController};
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};

pub struct AppState {
    pub engine: Mutex<Engine>,
    pub channel_test_stop: Arc<AtomicBool>,
    /// The speaker levels the matching noise plays with, which can change while it plays.
    pub test_speakers: Arc<Mutex<audio_engine::Speakers>>,
    pub channel_test_running: Arc<AtomicBool>,
    /// Keeps the IMMNotificationClient registration alive.
    pub watcher: Mutex<Option<DeviceWatcher>>,
    /// Debounce counter for default-device changes.
    pub default_gen: Arc<AtomicU64>,
    pub export_cancel: Arc<AtomicBool>,
    pub export_running: Arc<AtomicBool>,
    /// Audio file passed on the command line ("Open with" / drag onto the exe), taken once by the UI.
    pub launch_file: Mutex<Option<String>>,
    /// Path of the SOFA HRTF in use (None = built-in default).
    pub sofa_path: Mutex<Option<String>>,
    /// Windows endpoint volume of the selected output. The app has no volume of its own.
    pub volume: Mutex<Option<VolumeController>>,
    /// Follow Windows (default) or stay on a chosen device.
    pub policy: Mutex<Policy>,
    /// Switch to newly connected outputs automatically (when following Windows).
    pub auto_switch: AtomicBool,
    /// Endpoint ID in use (`None` = the Windows default), tracked here so device-event handling
    /// never has to wait for the engine lock.
    pub current_output: Mutex<Option<String>>,
    /// Sleep/resume recovery watch (a silent stream held open on the output).
    pub resume_watch: Mutex<Option<audio_hwtest::ResumeWatch>>,
    /// A hardware measurement is in progress (they open their own streams, so run one at a time).
    pub measuring: std::sync::atomic::AtomicBool,
    /// Autosave and crash recovery for the open work (set once the application data folder is known).
    pub recovery: Mutex<Option<session_model::recovery::Recovery>>,
    /// Work found from a run that did not close cleanly, waiting for the user to restore or discard it.
    pub pending_recovery: Mutex<Option<crate::dto::RecoveryDto>>,
    /// Identity of the work in progress, for autosaves.
    pub autosave_id: String,
    /// The production studio: the multitrack session being edited and its undo history.
    pub studio: Mutex<crate::studio::Studio>,
    /// Plays a sound by itself while the work goes on.
    pub audition: Mutex<Option<Engine>>,
    /// The recording in progress, if there is one.
    pub recording: Mutex<Option<crate::record::Recording>>,
    /// The inputs that are heard, if any are. Taken after `recording` when both are needed.
    pub monitor: Mutex<Option<crate::monitor::Monitor>>,
    /// Pages beside the Studio hold changes that are not in the project's file.
    pub pages_unsaved: AtomicBool,
}

impl AppState {
    pub fn new() -> Self {
        // The engine's own output stage stays at unity: the level at the speakers is the Windows
        // volume, and the engine's gain/limiter are sound-design tools.
        let mut engine = Engine::new(SinkKind::Device(
            std::env::var("VYOM_DEVICE").ok().filter(|d| !d.is_empty()),
        ));
        engine.set_volume(1.0);
        Self {
            // VYOM_DEVICE=<name substring> starts on that endpoint (test and kiosk use).
            engine: Mutex::new(engine),
            channel_test_stop: Arc::new(AtomicBool::new(false)),
            test_speakers: Arc::new(Mutex::new(audio_engine::Speakers::FLAT)),
            channel_test_running: Arc::new(AtomicBool::new(false)),
            watcher: Mutex::new(None),
            default_gen: Arc::new(AtomicU64::new(0)),
            export_cancel: Arc::new(AtomicBool::new(false)),
            export_running: Arc::new(AtomicBool::new(false)),
            launch_file: Mutex::new(None),
            sofa_path: Mutex::new(None),
            volume: Mutex::new(None),
            policy: Mutex::new(Policy::Follow),
            auto_switch: AtomicBool::new(true),
            current_output: Mutex::new(None),
            resume_watch: Mutex::new(None),
            measuring: AtomicBool::new(false),
            recovery: Mutex::new(None),
            pending_recovery: Mutex::new(None),
            studio: Mutex::new(crate::studio::Studio::new()),
            audition: Mutex::new(None),
            recording: Mutex::new(None),
            monitor: Mutex::new(None),
            pages_unsaved: AtomicBool::new(false),
            autosave_id: format!(
                "w-{:x}-{:x}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
                std::process::id()
            ),
        }
    }
}
