//! Which output the app should be using, given what Windows reports.
//!
//! The default behaviour is to follow Windows: when you connect Bluetooth, USB or HDMI audio, or
//! Windows changes its default output, the app moves with it. Choosing a specific device pins it
//! (an explicit opt-in for people who want a fixed interface). If the output in use disappears, the
//! app falls back to the Windows default instead of going silent.
//!
//! This module is pure decision logic so every rule can be tested without hardware.

use audio_output_wasapi::DeviceEvent;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Follow Windows (the default).
    Follow,
    /// Always use this endpoint ID until it disappears.
    Pinned(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Windows changed its default output.
    DefaultChanged,
    /// The output in use was disconnected or disabled.
    Disconnected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Ignore,
    /// Move to the Windows default output.
    UseDefault(Reason),
    /// A new output connected: move to this endpoint (after verifying it is a live render endpoint).
    UseDevice(String),
}

/// Decide what to do about one device event.
///
/// `current` is the endpoint ID in use right now (`None` means "the Windows default").
pub fn decide(
    policy: &Policy,
    auto_switch: bool,
    current: Option<&str>,
    ev: &DeviceEvent,
) -> Action {
    match ev {
        DeviceEvent::DefaultChanged { .. } => match policy {
            Policy::Follow => Action::UseDefault(Reason::DefaultChanged),
            Policy::Pinned(_) => Action::Ignore,
        },
        DeviceEvent::Added { id } | DeviceEvent::State { id, active: true } => match policy {
            Policy::Follow if auto_switch && current != Some(id.as_str()) => {
                Action::UseDevice(id.clone())
            }
            _ => Action::Ignore,
        },
        DeviceEvent::Removed { id } | DeviceEvent::State { id, active: false } => {
            if current == Some(id.as_str()) {
                Action::UseDefault(Reason::Disconnected)
            } else {
                Action::Ignore
            }
        }
    }
}

/// How long to let Windows settle before acting. A newly connected Bluetooth endpoint needs longer
/// to become usable than a plain default-device change.
pub fn settle_ms(action: &Action) -> u64 {
    match action {
        Action::UseDevice(_) => 1500,
        _ => 500,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(id: &str) -> DeviceEvent {
        DeviceEvent::Added { id: id.into() }
    }
    fn state(id: &str, active: bool) -> DeviceEvent {
        DeviceEvent::State {
            id: id.into(),
            active,
        }
    }
    fn removed(id: &str) -> DeviceEvent {
        DeviceEvent::Removed { id: id.into() }
    }
    fn default_changed() -> DeviceEvent {
        DeviceEvent::DefaultChanged {
            id: Some("x".into()),
        }
    }

    #[test]
    fn following_windows_moves_with_the_default_output() {
        assert_eq!(
            decide(&Policy::Follow, true, None, &default_changed()),
            Action::UseDefault(Reason::DefaultChanged)
        );
        // Also when the app had auto-switched to a specific device earlier.
        assert_eq!(
            decide(&Policy::Follow, true, Some("bt"), &default_changed()),
            Action::UseDefault(Reason::DefaultChanged)
        );
        assert_eq!(
            decide(&Policy::Follow, false, None, &default_changed()),
            Action::UseDefault(Reason::DefaultChanged)
        );
    }

    #[test]
    fn a_newly_connected_output_is_switched_to_when_auto_switch_is_on() {
        assert_eq!(
            decide(&Policy::Follow, true, None, &added("bt")),
            Action::UseDevice("bt".into())
        );
        assert_eq!(
            decide(&Policy::Follow, true, None, &state("bt", true)),
            Action::UseDevice("bt".into())
        );
        assert_eq!(
            decide(&Policy::Follow, true, Some("speakers"), &state("bt", true)),
            Action::UseDevice("bt".into())
        );
    }

    #[test]
    fn auto_switch_off_ignores_new_outputs_but_still_follows_the_default() {
        assert_eq!(
            decide(&Policy::Follow, false, None, &added("bt")),
            Action::Ignore
        );
        assert_eq!(
            decide(&Policy::Follow, false, None, &state("bt", true)),
            Action::Ignore
        );
        assert_eq!(
            decide(&Policy::Follow, false, None, &default_changed()),
            Action::UseDefault(Reason::DefaultChanged)
        );
    }

    #[test]
    fn the_output_already_in_use_is_not_switched_to_again() {
        assert_eq!(
            decide(&Policy::Follow, true, Some("bt"), &state("bt", true)),
            Action::Ignore
        );
    }

    #[test]
    fn a_pinned_device_ignores_everything_except_its_own_disappearance() {
        let pinned = Policy::Pinned("usb".into());
        assert_eq!(
            decide(&pinned, true, Some("usb"), &default_changed()),
            Action::Ignore
        );
        assert_eq!(
            decide(&pinned, true, Some("usb"), &added("bt")),
            Action::Ignore
        );
        assert_eq!(
            decide(&pinned, true, Some("usb"), &state("bt", true)),
            Action::Ignore
        );
        assert_eq!(
            decide(&pinned, true, Some("usb"), &removed("usb")),
            Action::UseDefault(Reason::Disconnected)
        );
        assert_eq!(
            decide(&pinned, true, Some("usb"), &state("usb", false)),
            Action::UseDefault(Reason::Disconnected)
        );
    }

    #[test]
    fn losing_the_output_in_use_falls_back_to_the_default() {
        assert_eq!(
            decide(&Policy::Follow, true, Some("bt"), &removed("bt")),
            Action::UseDefault(Reason::Disconnected)
        );
        assert_eq!(
            decide(&Policy::Follow, true, Some("bt"), &state("bt", false)),
            Action::UseDefault(Reason::Disconnected)
        );
    }

    #[test]
    fn unrelated_devices_disconnecting_do_nothing() {
        assert_eq!(
            decide(&Policy::Follow, true, None, &removed("other")),
            Action::Ignore
        );
        assert_eq!(
            decide(&Policy::Follow, true, Some("bt"), &removed("other")),
            Action::Ignore
        );
        assert_eq!(
            decide(
                &Policy::Pinned("usb".into()),
                true,
                Some("usb"),
                &state("other", false)
            ),
            Action::Ignore
        );
    }

    #[test]
    fn a_new_output_gets_longer_to_settle_than_a_default_change() {
        assert!(
            settle_ms(&Action::UseDevice("bt".into()))
                > settle_ms(&Action::UseDefault(Reason::DefaultChanged))
        );
    }
}
