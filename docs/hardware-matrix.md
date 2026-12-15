# Hardware matrix

What has been run on real hardware, what has not, and how to fill the gaps. Reports for each run are in
`docs/hardware-results/`. Run a pass on any connected endpoint with `tools/hardware-pass.ps1`.

## Machine used so far

ASUS ROG Zephyrus G15 (GA503RM), AMD Ryzen 7 6800HS, Windows 11 Pro build 26300.

## Results

| Endpoint | Type | State | Probe | Real playback | Channel test | Notes |
|---|---|---|---|---|---|---|
| Speakers (Realtek(R) Audio) | Built-in, stereo | Tested 2026-12-14 | 48 kHz, 2 ch float mix; Float32 and PCM16 accepted for stereo, 5.1 and 7.1 | 0 underruns, stereo and 7.1 render | 0 underruns, left then right | Shared mode only. The driver reports a 10 ms minimum period, so low-latency mode gives no gain here. 5.1 and 7.1 are accepted and downmixed by Windows; there are no surround speakers. |
| AI Noise-cancelling Output (ASUS Utility) | Virtual | Probed only | Same as above | Not played | Not played | A software endpoint; nothing to listen to. |
| Headphones (OnePlus Buds 3) | Bluetooth (A2DP) | Tested 2026-12-14 | 48 kHz, 2 ch float mix; Float32 and PCM16 accepted for stereo, 5.1 and 7.1 | 0 underruns over 6 s of music | 0 underruns, left then right | Shared mode, 10 ms period. Bluetooth transport latency is added by the link, outside WASAPI, and is not measured here. Whether it sounded is not recorded (run with `-Ask`). Disconnect and recovery not yet tested. |
| EarPods | Wired | Not connected | | | | |
| USB audio interface or DAC | USB | None present | | | | |
| HDMI or receiver with 5.1 or 7.1 speakers | HDMI | None present | | | | The only way to verify real surround. |

## What a pass proves, and what it does not

- The probe shows what Windows accepts for the endpoint in shared mode.
- Playback and the channel test show what the engine sent: no underruns, buffer level and per-channel peaks.
- Only a person listening can confirm that a speaker sounded. Use `-Ask` to record your answers in the report.
- `audio-lab measure latency|polarity|sweep` captures the post-mixer loopback of an endpoint (or a real input with
  `--input`) and proves the bytes left the engine, channel by channel. Loopback is digital: it cannot see a driver
  or DAC that drops audio after the mixer. Use `--input <capture endpoint>` with a cable for that.

## Still to do (needs devices or time)

1. Bluetooth: connect the earbuds, run `.\tools\hardware-pass.ps1 -Device "OnePlus" -Ask`, then switch the
   earbuds off during playback and confirm the app reports the lost device and recovers when they return.
2. Wired headphones and a USB DAC: `-Device "EarPods" -Ask`, `-Device "<name>" -Ask`.
3. Real surround: an HDMI receiver or a multichannel interface, `-Layout 5.1 -Ask` and `-Layout 7.1 -Ask`.
4. Long runs: 8 and 24 hour soaks with `audio-lab soak`. A 120 minute soak passed earlier with no underruns and flat memory.
5. A clean Windows 10 machine and a clean Windows 11 install of the installer.
