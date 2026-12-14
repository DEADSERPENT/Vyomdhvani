// The Guide: the explanations that used to sit inside the working screens. The screens keep a short
// line and link here. Written for engineers and sound designers; each topic says what the control does
// and where its limits are.

export interface HelpTopic {
  id: string;
  group: string;
  title: string;
  /** Paragraphs, in order. */
  body: string[];
}

export const HELP: HelpTopic[] = [
  {
    id: "overview",
    group: "Start",
    title: "How Vyomdhvani works",
    body: [
      "One processing graph runs everything: equaliser, effects rack, spatial stage, bass management, output gain and a true-peak limiter. Live playback and offline export run the same code, so what you hear is what is written.",
      "Nothing leaves this machine: there is no account, no cloud and no telemetry.",
      "The header shows the signal path as the engine reports it: the source format, the processing, the output device, and the layout actually rendered.",
    ],
  },
  {
    id: "orbit",
    group: "Spatial",
    title: "Orbit (8D)",
    body: [
      "“8D” is an effect label, not an eight-channel format. A circular trajectory drives an equal-power pan of the mid signal while the side signal stays in place.",
      "The marker on the arc is the actual stereo position. It works on speakers and headphones and is a stereo pan, not binaural rendering.",
    ],
  },
  {
    id: "upmix",
    group: "Spatial",
    title: "Stereo to 5.1 / 7.1 upmix",
    body: [
      "An algorithmic distribution of the two existing channels to 5.1 or 7.1 (separate side and back speakers). It cannot recover discrete surround recordings.",
      "The centre is extracted only from correlated, centred content. Surrounds come from the decorrelated difference signal and mute on phase-inverted input.",
      "The LFE stays silent unless you enable the synthetic feed (the mid signal low-passed at 120 Hz). Bass management is separate and moves low frequencies from the main channels to the LFE at 80 Hz.",
      "A stereo or Bluetooth endpoint accepts 5.1 and downmixes it. Run the channel test on the Devices page to confirm every channel reaches a real speaker.",
    ],
  },
  {
    id: "hrtf",
    group: "Spatial",
    title: "HRTF orbit and virtual surround (headphones)",
    body: [
      "HRTF orbit circles the mid signal around the listener through a head-related transfer function (Steam Audio), including behind you, while the side signal stays in place. Headphones only.",
      "Virtual 5.1 / 7.1 upmixes stereo (5.1 and 7.1 sources go in directly) and renders every speaker feed through the HRTF as its own source at its own angle, then sums them. It is not a rotation of the whole programme.",
      "A generic HRTF is not personalised, so externalisation varies between listeners. Both modes add 128 frames of latency, compensated across every mode.",
    ],
  },
  {
    id: "objects",
    group: "Spatial",
    title: "Objects: placing each channel in 3D",
    body: [
      "Objects mode treats every channel of the file as its own source. A stereo file gives two sources, a 5.1 or 7.1 file gives six or eight (channel 4 is the LFE, which has no direction). Each source has an azimuth (0° is straight ahead, positive to the right), an elevation, a gain and a mute. Drag a source on the pad, or set its values exactly with the sliders or the arrow keys.",
      "Headphones render each source through the HRTF as a point source at its own direction. 5.1 and 7.1 speakers pan each source between the nearest speakers (VBAP), with the total power kept constant, so a source never gets louder or quieter as it moves. The LFE source feeds the LFE channel.",
      "The listener turn swings the whole scene the way turning your head would: turn right and every source moves to your left.",
      "Live playback and export run the same graph with the same settings, so what you hear is what is written. A moving source glides over 10 ms and never clicks. Objects mode takes files of 1, 2, 6 or 8 channels. Automating movement over time is not part of this version.",
    ],
  },
  {
    id: "sofa",
    group: "Spatial",
    title: "Loading a SOFA HRTF",
    body: [
      "Load SOFA accepts SimpleFreeFieldHRIR files (AES69). The file is inspected first: convention, sample rate, measurement positions, coverage and licence. A file that is unsupported or malformed is refused with the reason, and the previous HRTF stays in use.",
      "Measurements are converted to the app's coordinate frame (azimuth clockwise from the front). Holes in the coverage, such as no measurements below about −40° elevation, are reported.",
      "The chosen HRTF applies to live playback and to export, and is remembered between sessions. Check the licence of any file before redistributing audio rendered with it.",
    ],
  },
  {
    id: "layout",
    group: "Spatial",
    title: "Speaker arrays (any size)",
    body: [
      "Turn on Custom speaker array to design a layout of any size, up to 256 speakers. Start from a preset (stereo up to 22.2, an Atmos-style 7.1.4 or 9.1.6, a cube) or a ring or dome of any size, then place each speaker by dragging it in the listening field or typing exact azimuth, elevation and distance.",
      "Every speaker is assigned to an output channel, with its own trim and delay. Align sets each speaker's delay so every speaker's sound reaches the listener at the same time, from its distance (speed of sound 343 m/s). Several speakers can share an output; they then carry the same signal. The editor warns about shared outputs, speakers in the same direction and layouts with no speaker in front.",
      "Export renders the processing graph first (equaliser, effects, gain), then pans the result to the array with vector-base amplitude panning (VBAP): a flat ring pans between the two neighbouring speakers, and a layout with height pans inside the triangle of three. Gains are power-normalised, so a source keeps its loudness wherever it sits. A final true-peak limiter holds the ceiling at the speakers. Each source channel is placed at its standard direction (ITU-R BS.775); the LFE goes to the subwoofers.",
      "Bass management high-passes the main speakers at 80 Hz and sends the low end of every channel to the subwoofers. A subwoofer has no direction; it is placed near the floor for show.",
      "The result is a WAV file with one channel per output and no standard speaker mask (direct out, numbered by output). FLAC is limited to 8 channels and standard layouts, so arrays export as WAV. Loudness is not reported for an array: BS.1770 weighting is defined for standard layouts.",
      "Limits: the array renders on export. Live playback uses the standard layouts, and live output is limited by how many channels the audio device offers. VBAP places phantom sources between speakers; it does not model the room, and it cannot add height to a source that has none. The 22.2 and Atmos-style presets use common published angles and are starting points: edit them to match the room.",
      "Save writes the layout to a file you can reopen or share; Open reads one back after checking it.",
    ],
  },
  {
    id: "field",
    group: "Spatial",
    title: "The listening field",
    body: [
      "The 3D view is a visualisation. The audio engine does all processing; the field draws what it reports.",
      "Speaker glow, wavefront rings and particle streams follow the real per-channel levels. The orbit ball sits at the processor's real phase. The head's ears light with the real left and right output level.",
      "Click a speaker for its exact azimuth, elevation, distance, output mask and live level. Speaker positions are the standard placement for the layout (ITU-R BS.775). The head is a stylised scan drawn larger than life.",
    ],
  },
  {
    id: "eq",
    group: "Processing",
    title: "Equaliser and output stage",
    body: [
      "Seven bands (low shelf, five bells, high shelf). The response curve is computed from the same filters the engine runs. Drag a node for frequency and gain, scroll for Q, double-click to zero a band.",
      "The limiter is a true-peak limiter with 1.5 ms lookahead and 4× oversampled detection. Switched off it is a true bypass with no added latency. Exports report their measured true peak.",
      "Output gain is applied before the limiter. Compare processed and original at matched loudness; a louder signal is not a better one.",
      "The spectrum behind the curve is measured by the engine while it plays: the outline is the source before processing, the fill is the final output. Scales run from 0 dBFS at the top, where a full-scale sine reads 0 dB.",
      "Solo plays only what a band acts on, a band-pass at its frequency and Q, for finding a resonance by ear. Power bypasses one band and keeps its settings.",
      "Auto-gain lowers the output by the loudness the EQ adds, estimated on K-weighted pink noise, so a boost does not win a comparison by being louder. It is an estimate for broadband music; the A/B control on the Bench measures the real difference on your programme.",
    ],
  },
  {
    id: "dsp",
    group: "Processing",
    title: "Effects rack",
    body: [
      "Compressor: feed-forward, no lookahead, so it adds no latency. One detector across all channels keeps the stereo image steady.",
      "Filters: 2nd-order Butterworth, 12 dB per octave. High-pass and low-pass switch separately.",
      "Saturation: a tanh waveshaper with unity small-signal gain. It adds odd harmonics and no DC; more drive lowers the peak level rather than raising it.",
      "Stereo width: width scales the side signal; mid and side gains trim the two parts independently. Stereo material only.",
      "Crossfeed: for headphones, feeds a low-passed copy of each channel to the opposite ear so hard-panned material sounds less isolated.",
      "Modulation: chorus, flanger and phaser share one stage.",
      "Delay: up to 2 seconds. The feedback path is darkened so repeats sit behind the source.",
      "Reverb: early reflections plus a diffuse tail. Decay is the time for the tail to fall 60 dB at low frequencies (RT60); damping makes high frequencies die sooner. Reverb adds level, so match loudness before comparing.",
      "Venues are room characters built from these processors. Each venue's reverb time is measured from the rendered impulse response. They describe a room's character; they are not recordings or simulations of named buildings. A venue does not change the spatial mode.",
      "Processing order: equaliser, then the eight effects in the order shown in the Signal chain panel (default: filters, compressor, saturation, width, crossfeed, modulation, delay, reverb), then the spatial stage, bass management, gain and limiter. Move an effect with its arrows; order changes the sound, for example saturation before or after a filter. Bypass turns one effect off and keeps its settings. Playback ducks for a few milliseconds when the order changes so it never clicks.",
    ],
  },
  {
    id: "devices",
    group: "Devices",
    title: "Output devices",
    body: [
      "Follow Windows output moves with the Windows default and, with the switch on, moves to newly connected outputs such as Bluetooth, USB or HDMI audio. Pinning a device keeps playback on it. If a pinned output disconnects, the app falls back to the Windows default.",
      "If a saved output is no longer present (unplugged, disabled, or its ID changed after a driver update), the app follows the Windows default and says so on the Devices page.",
      "The probe shows what the Windows audio engine accepts for each layout. “Accepted” means the engine takes that format, not that the speakers exist: a stereo endpoint accepts 5.1 and downmixes it.",
      "Periods are what the driver reports, not measured round-trip latency. Low-latency shared mode requests the smallest engine period the driver offers (IAudioClient3); many drivers expose one fixed period, in which case the setting has no effect.",
    ],
  },
  {
    id: "channeltest",
    group: "Devices",
    title: "Channel test",
    body: [
      "Each channel plays alone for 2 s at −30 dBFS with its own tone: FL 400, FR 500, FC 600, BL 700, BR 800, SL 900, SR 1000 Hz. The LFE is an 80 Hz tone limited to 1 s.",
      "Start with the volume low. You should hear exactly one speaker at a time, in order. The test opens its own stream, separate from playback.",
      "Click a speaker pad to play only that channel. When the tone ends the page asks whether you heard it, and keeps a mark per speaker. The app can play a tone to an endpoint; only you can confirm that a speaker sounded.",
    ],
  },
  {
    id: "export",
    group: "Export",
    title: "Export formats and reports",
    body: [
      "Each file is written to a temporary name, validated by reading it back (rate, bit depth, channels, channel mask, length), then renamed. The source is never overwritten.",
      "WAV 16 and 24-bit get TPDF dither when reduced from float. WAV 32-bit integer is not dithered. WAV 32-bit float is a high-precision render format with large headroom; it does not restore detail a lossy source has already lost.",
      "FLAC 16 and 24-bit are lossless at that depth and are verified by decoding the file back sample for sample. FLAC carries up to 8 channels.",
      "Reports give integrated loudness (BS.1770-4), loudness range, sample peak and true peak, measured on the rendered signal before format reduction. A true peak above the limiter ceiling after export means sample-rate conversion or format reduction added peaks; lower the ceiling and re-render.",
      "Stems write the processed output as one mono WAV per output channel, plus a stems.json manifest, into a new folder. Every stem has the same length and starts at sample 0, so placing them at the same position in Reaper, Nuendo or a Wwise or FMOD project keeps them aligned; their sum is the multichannel render. A custom speaker array exports one stem per output, named after its speaker.",
      "Import stems reverses it: choose a stems.json or the mono files in channel order. They must be mono, share one sample rate and be exactly the same length, otherwise the import is refused instead of guessing at alignment. The set is assembled into a multichannel float WAV beside the stems (named after the source, ending _assembled_Nch) and opened. The engine opens 1, 2, 6 or 8 channels, so a custom array with another count can be exported as stems for a DAW but not opened here. Stems out and back in reproduce the render exactly; the test checks every sample.",
      "A session file (.vydsession, Ctrl+S and Ctrl+O) stores the queue, spatial mode, EQ, effects and their order, gain, limiter, speaker array and HRTF choice. It holds settings and file paths, never audio. Files are checked on opening; anything out of range is refused.",
    ],
  },
  {
    id: "licences",
    group: "Reference",
    title: "Licences and credits",
    body: [
      "Vyomdhvani is copyright 2026 Deadserpent Studios. All rights reserved.",
      "Binaural rendering uses Steam Audio 4.8.1 (Valve Corporation), under its own licence agreement. Decoding uses Symphonia and the pure-Rust Opus decoder (MPL-2.0). The interface uses Tauri, React and Three.js (MIT), and the Instrument Serif and Martian Mono typefaces (SIL Open Font Licence 1.1).",
      "The listener head in the Spatial field is derived from “Infinite, 3D Head Scan” by Lee Perry-Smith (www.triplegangers.com, Infinite Realities), licensed under Creative Commons Attribution 3.0 Unported. It was cropped, scaled and re-exported.",
      "Measured HRTF data offered in the Spatial page comes from the MIT Media Lab KEMAR set (Gardner and Martin, 1995; provided without usage restrictions) and the CIPIC database (The Regents of the University of California; any purpose with the copyright notice kept).",
      "The full per-package list, with versions and licences, is in docs/third-party-notices.md and is produced by the release licence audit.",
    ],
  },
  {
    id: "measure",
    group: "Reference",
    title: "Measurements",
    body: [
      "Loudness follows ITU-R BS.1770-4 and EBU R128 with gating; loudness range follows EBU Tech 3342. Results agree with ffmpeg's ebur128 filter within 0.03 LU on the test tracks.",
      "Peak meters show sample peak. True peak (4× oversampled) is reported by the analysis and by export.",
      "Input peak is the source before any processing. Headroom is measured to the limiter ceiling, or to full scale when the limiter is off. The clip counter counts output samples at or beyond full scale since the track was loaded.",
      "A/B on the Bench compares the processed signal with the original at the same loudness. The engine renders up to 45 s of the programme both ways, measures each with the BS.1770 meter and raises or lowers the original by the difference (limited to 24 dB). Changing anything while on B returns to A first. The spatial mode is the same in both; only the EQ, effects and gain differ.",
    ],
  },
  {
    id: "library",
    group: "Reference",
    title: "Library",
    body: [
      "The library remembers where audio files are and what they contain. Add a folder to scan it (up to 4 levels of subfolders and 2000 files, never following shortcuts or junctions) or add files one at a time. Properties are read from the file headers; nothing is decoded, copied or uploaded.",
      "Play opens a file, Queue adds it to the play queue, Remove forgets it (the file is not touched). A file with an audio extension that cannot be read as audio is skipped and counted, because the content, not the extension, decides.",
      "The play queue is on the right. Previous and next on the transport move through it, and a track that finishes goes on to the next.",
    ],
  },
  {
    id: "mastering",
    group: "Reference",
    title: "Mastering lab",
    body: [
      "Loudness follows ITU-R BS.1770-4 with gating, measured on the source file. Choose a delivery target (streaming, broadcast, a loud master) to see how far the programme is from it and the gain that would reach it. Targets are conventions; a service may change its own.",
      "Checks: true peak against the target's ceiling, clipped samples, crest factor (peak to average), DC offset, left-right balance, stereo correlation, and silence at the start, end and in the middle. Each finding says what it checked and uses a word (OK, Check, Fix, Info) as well as colour.",
      "The vectorscope and spectrogram show the live output after the limiter, so they reflect the EQ, effects and spatial mode. The vectorscope plots mid against side: a mono signal is a vertical line, wide stereo spreads sideways. Correlation near +1 is mono-compatible; below 0 means left and right cancel when summed. The spectrogram runs time left to right and frequency upward, 20 Hz to 20 kHz.",
    ],
  },
  {
    id: "settings",
    group: "Reference",
    title: "Settings and diagnostics",
    body: [
      "Motion can follow Windows, be reduced, or be full. Settings, the library list and the play queue are stored on this machine only; resetting them does not touch any audio file.",
      "The diagnostics report is for bug reports. File paths, folder names and audio file names are removed before it is shown, device identifiers are left out, and nothing is sent anywhere: it is copied only when you press Copy report. Open log folder shows the rotating log, which is redacted the same way.",
    ],
  },
];

export const HELP_BY_ID: Record<string, HelpTopic> = Object.fromEntries(HELP.map((t) => [t.id, t]));
