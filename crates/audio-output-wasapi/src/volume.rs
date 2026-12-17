//! Windows endpoint (master) volume and mute for a render device, with change notifications.
//!
//! Vyomdhvani has no output volume of its own: the app's volume control IS the Windows volume of the
//! selected output. The keyboard volume keys, the Windows mixer and the app therefore always agree,
//! and the engine's own gain stages remain pure sound-design tools.
//!
//! A dedicated COM thread owns the interfaces; callers talk to it through a small command channel.

use crate::device::open_device;
use crate::{ComGuard, Result, WasapiError};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;
use windows::core::implement;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::AUDIO_VOLUME_NOTIFICATION_DATA;
use windows::Win32::System::Com::CLSCTX_ALL;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VolumeState {
    /// Master volume scalar, 0.0..=1.0 (what Windows shows as 0-100%).
    pub volume: f32,
    pub muted: bool,
}

type Callback = Arc<dyn Fn(VolumeState) + Send + Sync>;

#[implement(IAudioEndpointVolumeCallback)]
struct Notifier {
    cb: Callback,
}

impl IAudioEndpointVolumeCallback_Impl for Notifier_Impl {
    fn OnNotify(&self, pnotify: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        if !pnotify.is_null() {
            // SAFETY: Windows passes a valid notification record for the duration of the call.
            let d = unsafe { &*pnotify };
            (self.cb)(VolumeState {
                volume: d.fMasterVolume.clamp(0.0, 1.0),
                muted: d.bMuted.as_bool(),
            });
        }
        Ok(())
    }
}

enum Cmd {
    Get(mpsc::Sender<Result<VolumeState>>),
    SetVolume(f32, mpsc::Sender<Result<()>>),
    SetMute(bool, mpsc::Sender<Result<()>>),
}

/// Handle to the endpoint volume of one device. Dropping it unregisters the notifications.
pub struct VolumeController {
    tx: Option<mpsc::Sender<Cmd>>,
    join: Option<JoinHandle<()>>,
}

impl Drop for VolumeController {
    fn drop(&mut self) {
        drop(self.tx.take()); // closes the channel; the thread unregisters and exits
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

const REPLY_TIMEOUT: Duration = Duration::from_secs(2);

impl VolumeController {
    fn ask<T>(&self, make: impl FnOnce(mpsc::Sender<Result<T>>) -> Cmd) -> Result<T> {
        let (rtx, rrx) = mpsc::channel();
        self.tx
            .as_ref()
            .ok_or_else(|| WasapiError("volume controller closed".into()))?
            .send(make(rtx))
            .map_err(|_| WasapiError("volume thread exited".into()))?;
        rrx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| WasapiError("volume request timed out".into()))?
    }

    pub fn get(&self) -> Result<VolumeState> {
        self.ask(Cmd::Get)
    }

    pub fn set_volume(&self, scalar: f32) -> Result<()> {
        self.ask(|r| Cmd::SetVolume(scalar.clamp(0.0, 1.0), r))
    }

    pub fn set_mute(&self, muted: bool) -> Result<()> {
        self.ask(|r| Cmd::SetMute(muted, r))
    }
}

/// Open the volume control of a render endpoint (`None` = default). `on_change` runs on a Windows
/// audio service thread whenever the volume or mute changes from anywhere (keyboard keys, mixer,
/// this app); keep it quick and non-blocking.
pub fn open_volume(
    selector: Option<&str>,
    on_change: impl Fn(VolumeState) + Send + Sync + 'static,
) -> Result<VolumeController> {
    let selector = selector.map(str::to_string);
    let cb: Callback = Arc::new(on_change);
    let (tx, rx) = mpsc::channel::<Cmd>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();

    let join = std::thread::Builder::new()
        .name("wasapi-volume".into())
        .spawn(move || {
            let setup =
                (|| -> Result<(ComGuard, IAudioEndpointVolume, IAudioEndpointVolumeCallback)> {
                    let com = ComGuard::new()?;
                    let dev = open_device(selector.as_deref())?;
                    let ep: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None)? };
                    let client: IAudioEndpointVolumeCallback = Notifier { cb }.into();
                    unsafe { ep.RegisterControlChangeNotify(&client)? };
                    Ok((com, ep, client))
                })();
            match setup {
                Ok((_com, ep, client)) => {
                    let _ = ready_tx.send(Ok(()));
                    let state = |ep: &IAudioEndpointVolume| -> Result<VolumeState> {
                        unsafe {
                            Ok(VolumeState {
                                volume: ep.GetMasterVolumeLevelScalar()?,
                                muted: ep.GetMute()?.as_bool(),
                            })
                        }
                    };
                    while let Ok(cmd) = rx.recv() {
                        match cmd {
                            Cmd::Get(r) => {
                                let _ = r.send(state(&ep));
                            }
                            Cmd::SetVolume(v, r) => {
                                let _ = r.send(
                                    unsafe { ep.SetMasterVolumeLevelScalar(v, std::ptr::null()) }
                                        .map_err(Into::into),
                                );
                            }
                            Cmd::SetMute(m, r) => {
                                let _ = r.send(
                                    unsafe { ep.SetMute(m, std::ptr::null()) }.map_err(Into::into),
                                );
                            }
                        }
                    }
                    // Bindings drop in reverse order: unregister, then client and endpoint, then COM.
                    unsafe {
                        let _ = ep.UnregisterControlChangeNotify(&client);
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })
        .map_err(|e| WasapiError(format!("could not start the volume thread: {e}")))?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(VolumeController {
            tx: Some(tx),
            join: Some(join),
        }),
        Ok(Err(e)) => {
            let _ = join.join();
            Err(e)
        }
        Err(_) => Err(WasapiError("volume thread exited during start-up".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn reads_and_changes_the_real_endpoint_volume_with_notifications() {
        let events: Arc<Mutex<Vec<VolumeState>>> = Arc::new(Mutex::new(Vec::new()));
        let e2 = events.clone();
        let Ok(ctl) = open_volume(None, move |s| e2.lock().unwrap().push(s)) else {
            eprintln!("SKIPPED: no controllable default render endpoint");
            return;
        };
        let original = ctl.get().expect("read volume");
        assert!((0.0..=1.0).contains(&original.volume));

        // Nudge by 1% and restore: inaudible, but proves set, get and the change notification.
        let nudged = if original.volume > 0.5 {
            original.volume - 0.01
        } else {
            original.volume + 0.01
        };
        ctl.set_volume(nudged).expect("set volume");
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while events.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let got = ctl.get().unwrap();
        ctl.set_volume(original.volume).expect("restore volume");
        let restored = ctl.get().unwrap();

        assert!(
            (got.volume - nudged).abs() < 0.02,
            "wrote {nudged}, read back {}",
            got.volume
        );
        assert!(
            (restored.volume - original.volume).abs() < 0.02,
            "volume not restored"
        );
        assert!(
            !events.lock().unwrap().is_empty(),
            "no change notification arrived"
        );
        assert_eq!(
            restored.muted, original.muted,
            "mute state must be untouched"
        );
    }

    #[test]
    fn controller_opens_and_closes_cleanly_repeatedly() {
        for _ in 0..5 {
            if let Ok(c) = open_volume(None, |_| {}) {
                let _ = c.get();
            }
        }
    }
}
