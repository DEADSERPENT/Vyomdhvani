//! Endpoint change notifications (IMMNotificationClient).
//!
//! A dedicated thread owns the COM registration; events are delivered to a callback that must be
//! quick and non-blocking (it runs on a Windows audio service thread). Dropping the watcher
//! unregisters cleanly.

use crate::{ComGuard, Result, WasapiError};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::{implement, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    Added {
        id: String,
    },
    Removed {
        id: String,
    },
    /// Endpoint became active (true) or was disabled / unplugged / removed (false).
    State {
        id: String,
        active: bool,
    },
    /// The default render (console) endpoint changed. `None` when there is no default left.
    DefaultChanged {
        id: Option<String>,
    },
}

type Callback = Arc<dyn Fn(DeviceEvent) + Send + Sync>;

#[implement(IMMNotificationClient)]
struct Notifier {
    cb: Callback,
}

fn text(p: &PCWSTR) -> String {
    unsafe { p.to_string().unwrap_or_default() }
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, state: DEVICE_STATE) -> windows::core::Result<()> {
        (self.cb)(DeviceEvent::State {
            id: text(id),
            active: state == DEVICE_STATE_ACTIVE,
        });
        Ok(())
    }
    fn OnDeviceAdded(&self, id: &PCWSTR) -> windows::core::Result<()> {
        (self.cb)(DeviceEvent::Added { id: text(id) });
        Ok(())
    }
    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        (self.cb)(DeviceEvent::Removed { id: text(id) });
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        id: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && role == eConsole {
            let s = text(id);
            (self.cb)(DeviceEvent::DefaultChanged {
                id: (!s.is_empty()).then_some(s),
            });
        }
        Ok(())
    }
    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(()) // far too chatty to be useful
    }
}

pub struct DeviceWatcher {
    stop: Option<mpsc::Sender<()>>,
    join: Option<JoinHandle<()>>,
}

impl Drop for DeviceWatcher {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Start watching render-endpoint changes. Returns once the registration is in place.
pub fn watch_devices(
    callback: impl Fn(DeviceEvent) + Send + Sync + 'static,
) -> Result<DeviceWatcher> {
    let cb: Callback = Arc::new(callback);
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let (ready_tx, ready_rx) = mpsc::channel::<Result<()>>();
    let join = std::thread::Builder::new()
        .name("wasapi-notify".into())
        .spawn(move || {
            let setup = (|| -> Result<(ComGuard, IMMDeviceEnumerator, IMMNotificationClient)> {
                let com = ComGuard::new()?;
                let en: IMMDeviceEnumerator =
                    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
                let client: IMMNotificationClient = Notifier { cb }.into();
                unsafe { en.RegisterEndpointNotificationCallback(&client)? };
                Ok((com, en, client))
            })();
            match setup {
                // Bindings drop in reverse order: client and enumerator first, COM last.
                Ok((_com, en, client)) => {
                    let _ = ready_tx.send(Ok(()));
                    // Block until the watcher is dropped (sender closed).
                    let _ = stop_rx.recv();
                    unsafe {
                        let _ = en.UnregisterEndpointNotificationCallback(&client);
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })
        .map_err(|e| WasapiError(format!("could not start the device watcher: {e}")))?;
    match ready_rx.recv() {
        Ok(Ok(())) => Ok(DeviceWatcher {
            stop: Some(stop_tx),
            join: Some(join),
        }),
        Ok(Err(e)) => {
            let _ = join.join();
            Err(e)
        }
        Err(_) => Err(WasapiError("device watcher exited during start-up".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_registers_and_unregisters_cleanly() {
        for _ in 0..5 {
            let w = watch_devices(|_| {}).expect("register");
            drop(w);
        }
    }

    #[test]
    fn notifier_translates_callbacks() {
        use std::sync::Mutex;
        let log = Arc::new(Mutex::new(Vec::new()));
        let l2 = log.clone();
        let n: IMMNotificationClient = Notifier {
            cb: Arc::new(move |e| l2.lock().unwrap().push(e)),
        }
        .into();
        let id: Vec<u16> = "dev-1\0".encode_utf16().collect();
        let p = PCWSTR(id.as_ptr());
        unsafe {
            n.OnDeviceAdded(p).unwrap();
            n.OnDeviceStateChanged(p, DEVICE_STATE(8)).unwrap();
            n.OnDefaultDeviceChanged(eRender, eConsole, p).unwrap();
            n.OnDefaultDeviceChanged(eRender, ERole(1), p).unwrap(); // non-console role is ignored
            n.OnDeviceRemoved(p).unwrap();
        }
        let got = log.lock().unwrap().clone();
        assert_eq!(
            got,
            vec![
                DeviceEvent::Added { id: "dev-1".into() },
                DeviceEvent::State {
                    id: "dev-1".into(),
                    active: false
                },
                DeviceEvent::DefaultChanged {
                    id: Some("dev-1".into())
                },
                DeviceEvent::Removed { id: "dev-1".into() },
            ]
        );
    }
}
