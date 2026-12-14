# Device compatibility

Windows 11 x64 is the supported platform. Windows 10 is untested.

## How Vyomdhvani decides what an endpoint can do

It never assumes. For each render endpoint it reads the engine mix format, asks `IsFormatSupported` for
stereo, 5.1 and 7.1 in float32 and 16-bit, and reads the shared-engine period range (`IAudioClient3`).
Everything shown on the Devices page is that measurement.

**"Accepted" does not mean the speakers exist.** The Windows audio engine accepts a 6- or 8-channel stream on a
stereo endpoint and downmixes it. Only the channel test proves routing: each channel plays alone, in order, at
-30 dBFS with its own tone (FL 400, FR 500, FC 600, BL 700, BR 800, SL 900, SR 1000 Hz; LFE 80 Hz, limited to 1 s).

## Tested hardware

| Endpoint | Mix format | Period | Result |
|---|---|---|---|
| Realtek speakers (laptop) | 48 kHz stereo float32 | 10 ms fixed (no low-latency range) | Stereo playback, 5.1 stream accepted (downmixed by Windows), zero underruns |
| OnePlus Buds 3 (Bluetooth) | 48 kHz stereo float32 | 10 ms fixed | Stereo and HRTF modes play with zero underruns. 5.1/7.1 are "accepted" but are downmixes: Bluetooth headphones are stereo |
| ASUS AI Noise-cancelling Output | listed, not played | | Virtual endpoint |

## Not yet validated (needs hardware this project does not have)

* A USB interface or HDMI receiver with a real 5.1 or 7.1 layout (channel test on real speakers, `0x3F` and `0x63F` masks,
  and whether `0xFF` "7.1 wide" is reported separately).
* Exclusive mode (not implemented by design; see the blueprint).
* A 2-hour soak on reference hardware. The `audio-lab soak` tool exists and has been run for short periods.
* Windows 10.

Run `audio-lab device probe` and `audio-lab channel-test --layout 5.1 --device <name>` on a new device and attach the
output when reporting a compatibility problem.

## Device changes

Endpoint additions, removals, state changes and default-device changes are observed through
`IMMNotificationClient`. If you chose "System default", the app follows the new default automatically; a pinned
device that disappears stops playback with a clear message and a reopen action. Bluetooth reconnects arrive as
state changes and are reported.

## Known limits

* Shared mode only. If the driver offers a low-latency engine period (`min < default`), it is shown; the tested
  drivers expose a fixed 10 ms.
* 7.1 output exists (upmix and passthrough), but physical 7.1 routing is unverified.
* The generic HRTF is not personalised; custom SOFA import is not implemented.
