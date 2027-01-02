import type { PageId } from "./store";


export interface HelpTopic {
  id: string;
  group: string;
  title: string;
  /** Paragraphs, in order. */
  body: string[];
  /** The page it is about. */
  page?: PageId;
  /** Topics that go on from here. */
  related?: string[];
}

export const HELP: HelpTopic[] = [
  {
    id: "overview",
    group: "Start",
    title: "How Vyomdhvani works",
    related: ["firststeps", "devices", "export"],
    body: [
      "Vyomdhvani uses a shared audio-processing engine for live playback and offline rendering. Its processing graph includes the equaliser, effects rack, spatial stage, bass management, output gain and true-peak limiter. The live and export paths share the same DSP stages, although output routing depends on the selected spatial mode and available playback layout.",
      "The application is designed to operate without an account or cloud service. Your output device, speaker calibration, library list, presets and preferences are stored on this machine. Diagnostic reports are prepared locally and are copied only when you request them.",
      "The control bar at the top shows the signal path reported by the engine: the source format, active processing, output device and output layout, with the buffer, underruns and latency beside it. The displayed output describes the format negotiated with the audio engine; it does not guarantee that every physical speaker is connected or reproducing sound.",
      "Custom speaker arrays are rendered during export. Live playback uses the supported standard output layouts and is limited by the channel capabilities of the selected audio device.",
    ],
  },
  {
    id: "orbit",
    group: "Spatial",
    title: "Original and 3D",
    page: "spatial",
    related: ["upmix", "hrtf"],
    body: [
      "Original plays the file as it is. Its panel shows the header facts, a goniometer, phase correlation and balance, and lets you check by ear in mono, left only, right only or swapped. These checks change monitoring only, never the export.",
      "3D splits a stereo file into centre, sides and ambience and places the parts around you. Choose a scene (Stage, Wide, Surround or Dome), shape it with width, height and distance, add a room, and let the parts stay still, drift or rotate. It plays on headphones through an HRTF, or on a 5.1, 7.1 or 7.1.4 array.",
      "Rotate turns the whole scene around you. It is an effect on the programme, not an eight-channel audio format.",
      "AB compares the current mode with the original at matched loudness.",
    ],
  },
  {
    id: "upmix",
    group: "Spatial",
    title: "Stereo to 5.1 / 7.1 upmix",
    page: "spatial",
    related: ["downmix", "channeltest"],
    body: [
      "The upmixer distributes the two existing stereo channels across a 5.1 or 7.1 output layout, including separate side and back speakers. It derives additional speaker feeds from the stereo signal; it cannot recover discrete surround recordings that are not present in the source.",
      "The centre is extracted from correlated, centred content. Surround feeds are derived from the decorrelated difference signal and are muted for phase-inverted input.",
      "Surround from: Ambience suits any stereo recording. Matrix Lt/Rt is for stereo that has surround encoded in it, such as film sound on two channels: what is out of phase between left and right goes back to the surrounds, what is in phase to the centre, and the stronger one is steered away from the other speakers.",
      "A 5.1, 7.1 or 7.1.4 file is converted instead. Every channel goes to its own speaker, and those without one are folded into the nearest. With Keep headroom off, 5.1 to 7.1 and back is the same audio.",
      "The LFE channel remains silent unless you enable the synthetic LFE feed, which uses the mid signal low-passed at 120 Hz. Bass management is a separate function: it redirects low frequencies from the main channels to the LFE at 80 Hz.",
      "A stereo endpoint cannot reproduce discrete 5.1 or 7.1 speaker outputs. Windows may accept a multichannel stream and downmix it to the available output layout. Run the channel test on the Devices page to check which physical speakers actually receive each channel.",
    ],
  },
  {
    id: "hrtf",
    group: "Spatial",
    title: "HRTF and virtual surround (headphones)",
    page: "spatial",
    related: ["sofa", "orbit"],
    body: [
      "3D on headphones renders each part through a head-related transfer function (Steam Audio), including positions behind and above the listener.",
      "Virtual 5.1 / 7.1 converts stereo into virtual surround. Native 5.1 and 7.1 sources can also be used directly. Each speaker feed is rendered through the HRTF as an independent source at its own angle, then summed. This is not a rotation of the entire programme.",
      "The supplied generic HRTF is not personalised to an individual listener, so the perception of externalisation and directional accuracy varies. Both modes add 128 frames of processing latency, which is compensated across the supported modes. The time represented by 128 frames depends on the sample rate.",
    ],
  },
  {
    id: "objects",
    group: "Spatial",
    title: "Objects: placing each channel in 3D",
    page: "spatial",
    related: ["orbit", "layout"],
    body: [
      "Objects mode treats every channel of the file as its own source. A stereo file gives two sources; a 5.1 or 7.1 file gives six or eight. In the one-based channel numbering used here, channel 4 of a multichannel source is the LFE and has no directional position. Each directional source has an azimuth (0° is straight ahead, positive angles are to the right), elevation, gain and mute control. Drag a source on the pad, or enter exact values with the sliders or arrow keys.",
      "On headphones, each source is rendered through the HRTF as a point source at its own direction. With 5.1 and 7.1 speaker outputs, each source is panned between the nearest speakers using vector-base amplitude panning (VBAP). The panning gains are power-normalised so movement between speakers does not intentionally change the source's total power. The LFE source feeds the LFE channel.",
      "The listener-turn control rotates the scene relative to the listener, as if turning your head. Turning right makes the sources appear to move to your left.",
      "Live playback and export use the same processing graph and object-position settings. A moving source is smoothed over 10 ms to reduce abrupt changes and clicks. Objects mode accepts files with 1, 2, 6 or 8 channels.",
    ],
  },
  {
    id: "sofa",
    group: "Spatial",
    title: "Loading a SOFA HRTF",
    page: "spatial",
    related: ["hrtf"],
    body: [
      "Load SOFA accepts supported SimpleFreeFieldHRIR files conforming to the AES69 SOFA convention. The file is inspected for its convention, sample rate, measurement positions and coverage. Available descriptive and licence metadata is displayed where present, but the application cannot independently verify ownership, licence validity or usage rights.",
      "Unsupported or malformed files are refused with an explanation, and the previously selected HRTF remains in use. Measurements are converted to the application's coordinate frame, with azimuth measured clockwise from the front. Gaps in measurement coverage, such as missing measurements below approximately −40° elevation, are reported.",
      "The selected HRTF is used for live playback and export and is remembered between sessions. Check the source dataset's terms before redistributing the HRTF file or audio produced using it, particularly where the dataset specifies restrictions on derived material.",
    ],
  },
  {
    id: "layout",
    group: "Spatial",
    title: "Speaker arrays (any size)",
    page: "spatial",
    related: ["calibration", "export"],
    body: [
      "Turn on Custom speaker array to design a layout of up to 256 speakers. Start from a preset, including layouts from stereo up to 22.2, Atmos-style 7.1.4 or 9.1.6, and cube configurations. You can also create a ring or dome of a chosen size. Place each speaker by dragging it in the listening field or entering exact azimuth, elevation and distance values.",
      "Every speaker is assigned to an output channel and has its own trim and delay. Align calculates a delay for each speaker from its distance so that sound from the speakers reaches the listening position at approximately the same time, using a speed of sound of 343 m/s. Multiple speakers can share one output; they then carry the same signal. The editor warns about shared outputs, speakers in the same direction and layouts with no speaker in front.",
      "During export, the processing graph runs first: equaliser, effects and gain. The result is then distributed across the array using vector-base amplitude panning (VBAP). A flat ring pans between neighbouring speakers; a layout with height pans within speaker triangles. Gains are power-normalised so a source maintains its intended power as it moves. A final true-peak limiter controls the output ceiling. Source channels are placed at their standard directions using ITU-R BS.775 positions; the LFE is routed to the configured subwoofers.",
      "Bass management high-passes the main speakers at 80 Hz and sends the low-frequency content of each channel to the subwoofers. A subwoofer has no directional position in the panning field; its displayed position is illustrative.",
      "A custom array exports as a WAV file with one channel per configured output and no standard speaker mask. Channels are numbered by output. FLAC is limited to eight channels and supported standard layouts, so custom arrays export as WAV. Loudness is not reported for custom arrays because the BS.1770 channel weighting used by the application is defined for supported standard layouts.",
      "Custom arrays are rendered during export. Live playback uses the standard layouts and is limited by the number of channels offered by the selected audio device. VBAP creates phantom sources between speakers; it does not model the room, and it cannot add height to a source that has no height information. The 22.2 and Atmos-style presets use common published angles as starting points. Adjust them to match the actual speaker positions in your room.",
      "Save writes the current layout to a file that you can reopen or share. Open loads a saved layout after checking its contents and values.",
    ],
  },
  {
    id: "field",
    group: "Spatial",
    title: "The listening field",
    page: "spatial",
    related: ["layout"],
    body: [
      "The 3D listening field is a visualisation of the audio engine's state. It does not perform audio processing; the engine processes the signal and the field displays the information reported by it.",
      "Speaker glow, wavefront rings and particle streams follow the reported per-channel levels. The orbit marker follows the processor's reported position. The listener's ears respond to the reported left and right output levels.",
      "Select a speaker to inspect its azimuth, elevation, distance, output mask and live level. Speaker positions follow the selected layout's configured placement. Standard layouts use their defined speaker positions, including ITU-R BS.775 positions where applicable. The listener head is a stylised visual model and is not drawn to physical scale.",
    ],
  },
  {
    id: "eq",
    group: "Processing",
    title: "Equaliser and output stage",
    page: "eq",
    related: ["dsp", "analyse"],
    body: [
      "The equaliser has seven bands: a low shelf, five bell filters and a high shelf. The response curve is calculated from the same filters used by the engine. Drag a node to adjust frequency and gain, scroll to adjust Q, or double-click a node to reset its band.",
      "The limiter is a true-peak limiter with 1.5 ms lookahead and 4× oversampled detection. When switched off, it is bypassed and adds no limiter latency. Export reports include measured true-peak information for the rendered signal.",
      "Output gain is applied before the limiter. When comparing processed and original audio, match their loudness. A louder signal is not necessarily a better-sounding signal.",
      "The spectrum behind the equaliser curve is measured by the engine during playback. The outline represents the source before processing; the fill represents the final output. The vertical scale runs from 0 dBFS at the top, where a full-scale sine wave reads 0 dBFS.",
      "Solo plays the frequency region affected by a band using a band-pass filter at that band's frequency and Q. Use it to identify resonances by ear. Power bypasses an individual band while retaining its settings.",
      "Auto-gain estimates the loudness change introduced by the equaliser using K-weighted pink noise, then adjusts output gain to compensate. It is an estimate for broadband material, not a measurement of your specific programme. The A/B control on the Bench measures the actual difference on the selected programme.",
    ],
  },
  {
    id: "dsp",
    group: "Processing",
    title: "Effects on the DSP page",
    page: "dsp",
    related: ["eq", "rack"],
    body: [
      "The page opens with every effect, its shape and its main settings. Choose one in the Signal chain or the overview to work on it; choose it again in the chain to return to the overview.",
      "Compressor: feed-forward compression with no lookahead, so the compressor itself adds no lookahead latency. One detector controls all channels to help keep the stereo image stable.",
      "Filters: second-order Butterworth filters with a 12 dB-per-octave slope. High-pass and low-pass filtering can be enabled separately.",
      "Saturation: a tanh waveshaper with unity small-signal gain. It adds odd harmonics and does not intentionally introduce a DC offset. Increasing drive changes the waveform and can reduce peak level rather than simply making the signal louder.",
      "Stereo width: width scales the side signal. Mid and side gains independently adjust the two components. This effect is intended for stereo material.",
      "Crossfeed: designed for headphones, crossfeed sends a low-passed copy of each channel to the opposite ear. This can make hard-panned material sound less isolated.",
      "Modulation: chorus, flanger and phaser share one processing stage. Their parameters determine the modulation behaviour.",
      "Delay: provides delay times up to two seconds. The feedback path is darkened so successive repeats sit behind the original signal.",
      "Reverb: combines early reflections with a diffuse tail. Decay describes the time for the tail to fall by 60 dB at low frequencies (RT60). Damping makes high frequencies decay sooner. Reverb can increase signal level, so match loudness when comparing it with the bypassed signal.",
      "Venues are room-character presets built from the available processors. Each venue's reverb time is measured from its rendered impulse response. These presets describe an acoustic character; they are not recordings or physical simulations of named buildings. Selecting a venue does not change the spatial mode.",
      "Processing order: equaliser, followed by the eight effects in the order shown in the Signal chain panel, then spatial processing, bass management, output gain and limiter. The default effects order is filters, compressor, saturation, width, crossfeed, modulation, delay and reverb. Use the move controls to change the order. Order matters: for example, saturation before a filter produces a different result from saturation after it. Bypass turns an effect off without discarding its settings. Playback is briefly ducked during order changes to reduce transition artefacts.",
    ],
  },
  {
    id: "downmix",
    group: "Spatial",
    title: "Downmix and speaker layouts",
    page: "spatial",
    related: ["upmix", "export"],
    body: [
      "When a file has more channels than the output, each extra channel is folded into the nearest speakers. The Downmix controls set how loud the centre, the surrounds, the height channels and the LFE are in that mix. They start at the ITU-R BS.775 levels, 3 dB down with the LFE left out, and are heard as you turn them.",
      "Keep headroom turns the whole mix down by as much as the channels could add up to. Switch it off for full level and let the limiter hold the peaks.",
      "To write another layout, add a Stereo, 5.1 or 7.1 render on the Export page. The controls are there too, and are kept in presets and in A and B.",
    ],
  },
  {
    id: "rack",
    group: "Studio",
    title: "Effects rack of a channel",
    page: "studio",
    related: ["modulation", "automation", "sidechain"],
    body: [
      "Every channel strip has a rack of effects between its compressor and its delay. Add effect opens the list: EQs and filters, dynamics, reverbs and delays, modulation, distortion, pitch, and repair. The signal takes them from left to right. Drag an effect, or press Alt and an arrow key on its name, to change the order.",
      "The lamp switches an effect off and keeps its settings. Pick an effect to see its settings; double-click a knob for its starting value, right-click it to type one. Presets has starting points, such as a slapback for the tape delay.",
      "Dynamic EQ, Compressor / Expander and Vocoder have a Key: choose another channel and the effect answers to that one.",
      "The convolution reverb plays through an impulse response, a recording of how a place or device answers a click. Load one from any audio file. It becomes part of the project and is packed with it.",
      "Every setting that is a knob can be automated: press A at the head of the track and find the effect in the list. Effects that need time to work are made up for, so all channels stay in time with each other and lanes land on the frame they are drawn at.",
    ],
  },
  {
    id: "modulation",
    group: "Studio",
    title: "Modulation",
    page: "studio",
    related: ["rack", "automation"],
    body: [
      "Under the effects of a channel strip, add an LFO, an envelope or a pattern of steps and choose what it moves: any knob of the strip or of an effect. Amount is how far, as a share of the knob's whole travel; below zero it goes the other way.",
      "Tempo ties the cycle to the bars; Free sets it in hertz. An envelope starts anew with each cycle. Drag across the steps to draw a pattern, and use Glide to run them together.",
      "A modulator moves the setting around where its knob or its automation lane has it, so the two work together. It depends only on the place in the timeline: every playback and every export is the same.",
    ],
  },
  {
    id: "parts",
    group: "Studio",
    title: "Parts, instruments and sounds",
    page: "studio",
    related: ["editing", "rack"],
    body: [
      "Press Part in the Studio's toolbar to add a pattern played by instruments: a beat, a bass line, chords, a pad, a tone or noise. It becomes a clip like any other: move it, split it, fade it, repeat it, send it through the mixer.",
      "Under Pattern, click a step to put a note there and click it again to take it away. Drag a note to move it and by its end to make it longer; the bars under the grid set how hard each one is played. Under Sound are the instruments that play it. Each has its presets, its knobs and the notes it answers to, and several can play together.",
      "The sampler and the granular synthesizer play recordings of yours. Add recordings gives each one its own notes, so a folder of hits becomes a kit, and a few notes of an instrument become the whole of it.",
      "Clips that play the same part change together. Press the button beside the length to change one of them alone.",
      "Sounds, beside Mixer, is the browser for your own files. Listen before you use one, tag it, search by name or tag, then drag it onto a track or make an instrument of it.",
    ],
  },
  {
    id: "freeze",
    group: "Studio",
    title: "Freeze, bounce and reverse",
    page: "studio",
    related: ["editing", "rack"],
    body: [
      "Freeze in the Inspector works a track out with its effects and plays the result, which leaves the processor free for the rest. Its level, pan, mute and sends still move. Unfreeze gives everything back as it was.",
      "Bounce writes the track with its effects to an audio file and puts it on a track of its own. The original stays, muted.",
      "Press R, or Reverse in the Inspector, to play a clip backwards. Its fades and its place stay where they are, and the file is not changed.",
    ],
  },
  {
    id: "analyse",
    group: "Studio",
    title: "Analysing and matching tone",
    page: "studio",
    related: ["eq", "mixing"],
    body: [
      "Press F6 in the Studio, or choose Analyse, to see the spectrum of a channel or of the mix. Compare it with another channel or with a finished record, and match their loudness so that only the tone differs.",
      "Match draws the EQ that takes one tone towards the other. Suggestions names what stands out, such as a resonance or a build-up of low mids, and says what it would change. Apply puts it on the channel's EQ as one step in the history.",
      "Masking shows where one channel hides another, by hearing bands. Point at a line to find it in the spectrum.",
      "On the EQ page, choose a channel above the curve to give it a curve of its own. The other channels keep the one they share.",
    ],
  },
  {
    id: "scenes",
    group: "Studio",
    title: "Channel presets and mixer scenes",
    page: "studio",
    related: ["mixing"],
    body: [
      "Presets in the title of a channel strip put a whole strip on the channel: gate, EQ, compressor, delay, reverb and limiter. Pick one that comes with the application, or keep your own under a name and use it in any project. The channel's own sidechain keys stay as they are.",
      "The scene key in the Studio's toolbar keeps the whole mixer: every fader, pan, mute, solo, strip, output, send, VCA and link. Click a scene to bring it back. That is one step in the history, so Ctrl+Z returns to where you were.",
      "Clips, names and automation are not part of a scene. Tracks added after it was kept stay as they are.",
    ],
  },
  {
    id: "automation",
    group: "Studio",
    title: "Automation in the Studio",
    page: "studio",
    related: ["modulation", "mixing"],
    body: [
      "Press A at the head of a track to open its automation lane, then choose what it moves: level, pan, mute, any send, or any setting of the channel strip, from an EQ band to the decay of a reverb. The plus key opens another lane under it. Buses and the master have theirs in the row under the tracks.",
      "Click in the lane to add a point, drag to move it, double-click to remove it. Points follow the grid when Snap is on. The point last touched has a ring: its shape says how the curve goes on from there. Straight is a line, Smooth starts and ends gently, and Hold stays until the next point and then jumps.",
      "A change happens on the exact sample it is drawn at, in playback and in the export. Frequencies and most times move by ratio, so a filter sweep takes as long for each octave.",
      "To record moves by hand, choose Touch or Latch in the Studio's toolbar and play. Touch writes while you hold a control and then goes back to what was there; Latch writes on from the first move until playback stops. You hear your hand while you move, and a pass is one step in the history. With playback stopped, a move sets the point at the playhead.",
      "Every fader, pan, mute, send and knob with a lane shows where the lane has it, and turns amber. In Read it follows and cannot be moved by accident.",
      "A setting with a lane follows the lane, not its knob or fader. A group marked off in the list is switched off in the channel strip: switch it on to hear its lane. Clear takes the automation away; closing a lane keeps it.",
    ],
  },
  {
    id: "routing",
    group: "Studio",
    title: "Routing in the Studio",
    page: "studio",
    related: ["mixing", "sidechain"],
    body: [
      "Press F4 in the Studio, or choose Routing beside Mix, to see what goes where. Channels are down the side and their destinations along the top. Out sends the whole signal to a bus or to the master; each channel has one output. Send adds some of it to a bus as well, at its own level.",
      "Drag a channel by its name onto a destination to connect it, or click a cell. Click a send to set its level, to take it before the fader, or to remove it. Click a lit Out to send the channel straight to the master again. Every change can be undone.",
      "Input is what a track records from. Choosing one arms the track.",
      "Sidechain shows which channel controls each gate and compressor. Connecting one switches that section on, and taking the key away switches it off.",
      "A shaded cell would make a loop: the destination already feeds that channel. Loops are never made, and what is playing goes on.",
    ],
  },
  {
    id: "sidechain",
    group: "Studio",
    title: "Sidechain in the Studio mixer",
    page: "studio",
    related: ["routing", "rack"],
    body: [
      "The gate and the compressor of a channel strip can answer to another channel. Open the strip with FX and choose the channel under Key. With the kick as the key of a bass compressor, the bass makes room each time the kick plays. With a kick as the key of a gate on a held tone, the tone sounds only with the kick.",
      "The key is taken after its channel's strip and before its fader. A muted track still works as a key, and moving its fader does not change the effect. The key stays in time with the audio it controls to the sample, in playback and in the export.",
      "The list offers every track and bus that the channel does not itself feed. When a key channel is deleted, the section it controlled is switched off; undo brings both back.",
    ],
  },
  {
    id: "devices",
    group: "Devices",
    title: "Output devices",
    page: "devices",
    related: ["monitoring", "calibration", "inputs"],
    body: [
      "The Devices page is the control room: outputs and inputs on the left, speaker calibration and the formats of the output in the middle, and live levels, the channel test and measurements on the right.",
      "Follow Windows output follows the Windows default device. With Switch to newly connected outputs on, the application moves to newly connected outputs such as USB, HDMI or Bluetooth devices. Pinning a device keeps playback on that device. If a pinned output disconnects, the application falls back to the Windows default.",
      "If a saved output is no longer available because it was unplugged, disabled or assigned a different device ID after a driver update, the application follows the Windows default and reports the change on the Devices page.",
      "Formats shows what the output takes for each layout: shared means through the Windows mixer, and excl. means directly by the hardware. This does not confirm that the physical speakers exist or that each channel reaches a separate speaker. A stereo endpoint may accept a multichannel stream and downmix it.",
      "Sample rates shows which rates the Windows mixer takes without converting and which the hardware takes directly, with how many bits.",
      "Reported periods are values provided by the audio driver; they are not measured round-trip latency. Low-latency shared mode requests the smallest engine period offered by the driver through IAudioClient3. Some drivers expose only one fixed period, in which case changing this setting has no effect.",
    ],
  },
  {
    id: "channeltest",
    group: "Devices",
    title: "Channel test",
    page: "devices",
    related: ["calibration", "hardware"],
    body: [
      "Each channel plays on its own for two seconds at −30 dBFS with a dedicated tone: FL 400 Hz, FR 500 Hz, FC 600 Hz, BL 700 Hz, BR 800 Hz, SL 900 Hz and SR 1000 Hz. The LFE test uses an 80 Hz tone limited to one second.",
      "Start with the listening volume low. You should hear one speaker at a time, in sequence. The channel test opens its own audio stream, separate from normal playback.",
      "Select a speaker on the pad to play only that channel. When the tone ends, the page asks whether you heard it and records your response for that speaker. The application can send a test tone to an output channel; only you can confirm that a physical speaker actually reproduced it.",
    ],
  },
  {
    id: "export",
    group: "Export",
    title: "Export formats and reports",
    page: "export",
    related: ["measure", "projects"],
    body: [
      "Each export is written to a temporary filename and validated by reading it back. Validation checks the sample rate, bit depth, channel count, channel mask, and duration before the file is renamed to its final name. The source file is never overwritten.",
      "The Studio's mix exports like a file: press Export the mix in the Studio, or Studio mix in the export queue. It is rendered from the first bar to the end of the last clip through every channel strip, bus, VCA and the master, then through the same processing as playback. The session can be played and edited while it renders; the export holds the mix as it was when the render started.",
      "WAV 16-bit and 24-bit exports use TPDF dither when reducing from floating-point audio. WAV 32-bit integer is not dithered. WAV 32-bit float is a high-precision render format with additional headroom; it cannot restore detail that a lossy source has already discarded.",
      "FLAC 16-bit and 24-bit exports are lossless at the selected bit depth. The application verifies them by decoding the exported file and comparing the decoded samples. FLAC supports up to eight channels.",
      "Reports include integrated loudness (BS.1770-4), loudness range, sample peak and true peak measured on the rendered signal before format reduction. These measurements describe that render stage; they are not a substitute for measuring the final exported file after bit-depth conversion. Conversion can change the final sample and true-peak measurements, so verify the exported file separately when a delivery ceiling is critical.",
      "Stems export the processed output as one mono WAV per output channel, together with a stems.json manifest, in a new folder. Every stem has the same length and starts at sample zero. Placing them at the same timeline position in Reaper, Nuendo, Wwise or FMOD keeps them aligned. Their channels can then be routed and summed to reconstruct the multichannel render. A custom speaker array exports one stem per configured output, named after its speaker.",
      "Import stems reverses the process. Select a stems.json manifest or the mono files in channel order. All files must be mono, share one sample rate and have exactly the same length. Otherwise, the import is refused rather than guessing at alignment. The set is assembled into a multichannel floating-point WAV beside the stems, named after the source with an _assembled_Nch suffix, and opened in the application. The engine accepts 1, 2, 6 or 8 channels, so a custom array with another channel count can be exported as stems for a DAW but cannot be opened here as one multichannel file. The stem round-trip test checks the reconstructed samples against the original render.",
      "A project file (.vyom) keeps the whole work: the Studio with its tracks, parts, mixer and automation, and the queue, spatial mode, equaliser, effects, mastering, speaker array and HRTF of the other pages. Press Ctrl+S on any page to save it, and Ctrl+O, a double-click or a drop on the window to open it: it comes back on the page you left. It names its audio files and does not contain them; keep them in the same folder and the folder can be moved. Collect into a folder on this page copies them together. Session files of earlier versions (.vydsession) open the same way.",
    ],
  },
  {
    id: "licences",
    group: "Reference",
    title: "Licences and credits",
    body: [
      "Vyomdhvani is copyright 2026 Deadserpent Studios. All rights reserved. The application also includes third-party software, datasets, fonts and artwork, which remain subject to their respective copyright notices and licence terms.",
      "Binaural rendering uses Steam Audio 4.8.1 from Valve Corporation, distributed under the Apache License, Version 2.0. Steam Audio includes additional third-party components with their own copyright notices and licence terms. These are listed in the accompanying Steam Audio third-party notices.",
      "The application uses open-source software including Symphonia, the pure-Rust Opus decoder, Tauri, React and Three.js. Individual packages can have different licence expressions and conditions. Their package names, versions, available licence texts and notices are documented in the generated third-party dependency inventory. Consult that inventory rather than assuming that all components use the same licence.",
      "The Instrument Serif and Martian Mono typefaces are distributed under the SIL Open Font License 1.1. The listener head in the Spatial field is derived from “Infinite, 3D Head Scan” by Lee Perry-Smith (Triple Gangers / Infinite Realities), licensed under Creative Commons Attribution 3.0 Unported. The model was cropped, scaled and re-exported.",
      "The bundled HRTF measurement data includes the MIT Media Lab KEMAR dataset (Gardner and Martin, 1995) and CIPIC Subject 003 from the University of California, Davis. The KEMAR dataset is provided without usage restrictions and requests academic citation. The CIPIC terms permit use and redistribution subject to retaining the copyright notice and disclaimer; the dataset also requests written acknowledgement for commercial products. See the bundled HRTF data notice for the applicable terms and source references.",
      "The full third-party notices, including package versions, licence expressions and available licence texts, are available in the application's Third-party notices viewer. The release inventory is generated from the locked Windows release dependency graph and the frontend production dependency graph. It is an inventory of licence evidence, not a legal compliance certification.",
    ],
  },
  {
    id: "measure",
    group: "Reference",
    title: "Measurements",
    page: "bench",
    related: ["mastering"],
    body: [
      "Loudness measurement follows ITU-R BS.1770-4, with gating, and loudness range follows EBU Tech 3342. The application's test tracks agree with the ffmpeg ebur128 filter within 0.03 LU under the tested conditions. The implemented BS.1770 revision is identified here so that measurements are not mistaken for a different revision.",
      "Peak meters show sample peak. True peak is estimated using 4× oversampling and is reported by analysis and export measurements. Sample peak and true peak are different measurements: the reconstructed waveform between samples can exceed the largest stored sample value.",
      "Input peak is the source peak before processing. Headroom is measured relative to the limiter ceiling, or to full scale when the limiter is off. The clip counter counts output samples at or beyond full scale since the track was loaded.",
      "A/B on the Bench compares the processed signal with the original at matched loudness. The engine renders up to 45 seconds of the programme both ways, measures each using the BS.1770 meter and adjusts the original by the difference, limited to 24 dB. Changing a setting while on B returns to A first. The spatial mode remains the same in both paths; only the equaliser, effects and gain differ.",
    ],
  },
  {
    id: "library",
    group: "Reference",
    title: "Library",
    page: "library",
    related: ["projects"],
    body: [
      "The library remembers where audio files are and information read from their headers. Add a folder to scan it, up to four levels of subfolders and 2,000 files, or add files individually. The scan does not follow shortcuts or directory junctions. Properties are read from file headers; files are not decoded, copied or uploaded during the scan.",
      "Play opens a file, Queue adds it to the play queue, and Remove forgets the library entry without touching the original file. A file with an audio extension that cannot be read as audio is skipped and counted. The file's contents, not its extension, determine whether it is recognised as audio.",
      "The play queue is on the right and is kept in a project. Previous and Next on the transport move through the queue, and a track that finishes advances to the next queued track.",
    ],
  },
  {
    id: "mastering",
    group: "Processing",
    title: "Mastering lab",
    page: "mastering",
    related: ["measure", "export"],
    body: [
      "Loudness is measured using ITU-R BS.1770-4 with gating, on the source file. Choose a delivery target, such as streaming, broadcast or a loud master, to see how the programme compares with that reference and what gain change would reach it. Targets are reference conventions; individual services and broadcasters may apply different or updated requirements.",
      "The checks include true peak against the selected target ceiling, clipped samples, crest factor (peak relative to average level), DC offset, left-right balance, stereo correlation and silence at the beginning, end and middle of the programme. Each finding explains what was checked and uses a status word—Pass, Review, Fail or Info—in addition to colour.",
      "The vectorscope and spectrogram show the live output after the limiter, so they reflect the equaliser, effects and spatial mode. The vectorscope plots mid against side: a mono signal appears as a vertical line, while wider stereo material spreads horizontally. Correlation near +1 indicates strong mono compatibility; a value below 0 indicates that some left and right content cancels when summed. The spectrogram displays time from left to right and frequency vertically, from 20 Hz to 20 kHz.",
    ],
  },
  {
    id: "settings",
    group: "Reference",
    title: "Settings and diagnostics",
    page: "settings",
    related: ["projects", "licences"],
    body: [
      "Motion can follow the Windows setting, be reduced or run at full motion. Your output device, speaker calibration, the library list, saved presets and templates, the HRTF and these preferences are stored on this machine. Resetting preferences does not delete or modify audio files.",
      "Vyomdhvani opens with a clean workspace every time: no track, an empty queue, and every page at its starting settings. To carry on with a piece of work, save it as a project and open the project. When you close the application, start a new project or open another one with unsaved work, you can save it, discard it or stay. After that every page starts afresh.",
      "The diagnostic report is designed for troubleshooting. It excludes file paths, folder names, audio filenames and device identifiers before it is displayed or copied. Device names may still appear where they are useful for identifying an audio-output problem. Reports are not automatically uploaded or transmitted. Copy report places the prepared report on your clipboard only when you request it.",
      "Open log folder opens the application's local log directory. Log files are intended for troubleshooting and may contain additional diagnostic details that are not included in the sanitised report. Review their contents before sharing them, particularly if they may contain file paths, filenames or other information about your system.",
    ],
  },
  {
    id: "firststeps",
    group: "Start",
    title: "First steps",
    page: "bench",
    related: ["projects", "recording", "editing"],
    body: [
      "Drop an audio file on the window, or press Open a file. WAV, FLAC, MP3, AAC, OGG, Opus and AIFF are read. The first file opens the Spatial page, where Original plays it as it is and 3D places it around you.",
      "Shape the tone on the EQ page and add effects on the DSP page. Every change is heard at once. A and B keep two versions of a page to switch between, and Ctrl+Z steps back.",
      "Mastering measures the file against a delivery target. Export writes the result with the same processing you hear.",
      "For more than one recording, open the Studio: import files onto tracks, record, build parts and mix.",
      "Nothing is chosen for you when a page opens. Select a band, an effect or a source to see its settings.",
    ],
  },
  {
    id: "projects",
    group: "Start",
    title: "Projects, backups and templates",
    page: "settings",
    related: ["settings", "export"],
    body: [
      "A project is one .vyom file with the work of every page. Ctrl+S saves it, Ctrl+Shift+S saves it under another name and Ctrl+O opens one.",
      "Each time a save replaces a project, the version before it is kept. Project backups in Settings lists them: Restore opens one, and Back up now keeps one at once.",
      "A template keeps a starting point without the audio: the spatial mode, the processing, the speaker array and the HRTF.",
      "Project media in Settings names the audio files the project uses, finds missing ones again and collects them all into one folder to move or archive.",
      "Work that changed is autosaved every 30 seconds. If the application or the computer stops, the next start offers it back.",
    ],
  },
  {
    id: "editing",
    group: "Studio",
    title: "Tracks, clips and the timeline",
    page: "studio",
    related: ["recording", "automation", "shortcuts"],
    body: [
      "Import puts audio files on tracks of their own. Drag a clip to move it, its edges to trim it and its upper corners to fade it. The file on disk is never changed.",
      "Select moves and trims; Split cuts a clip where you click, and S cuts at the playhead. Snap keeps edits on the grid and on the edges of other clips, and the list beside it sets the grid.",
      "Click the ruler to place the playhead. Hold Shift and drag along it to mark a range: Loop repeats it, and recording uses it for Punch and Takes. Marker names a position you want to come back to.",
      "S, M and L set the height of the tracks. Hold Ctrl and turn the wheel to zoom at the pointer.",
      "Under the timeline, Editor shows the selected clip or part, Mixer the channels, Takes the takes of a track and Sounds your own files. Drag the edge above them to give them more room.",
      "Crossfade joins a clip to the next one on its track. Repeat copies it behind itself.",
    ],
  },
  {
    id: "recording",
    group: "Studio",
    title: "Recording, takes and comping",
    page: "studio",
    related: ["inputs", "editing"],
    body: [
      "Arm a track with R at its head and choose its input and channels in the Inspector. Several tracks can record together, each from an input of its own. Record starts at the playhead.",
      "Free records until you stop. Punch plays a bar, then replaces only the range on the ruler. Takes goes round the range and keeps every time round as a take.",
      "Takes under the timeline shows them one above the other. Drag across a take to use that part of it; the track plays what you chose, with the joins faded. Nothing is thrown away, so you can choose again at any time.",
      "Hear input plays the input as you perform. Use headphones, so the microphone does not hear the speakers. If a loop starts to howl, it is cut off at once.",
      "Measure finds how long sound takes from the output into the input. Takes are then placed in time with the music you played to.",
      "Recordings are written to disk as they are made. If the computer stops in the middle, the next start brings back what was recorded.",
    ],
  },
  {
    id: "mixing",
    group: "Studio",
    title: "The mixer, buses, VCAs and links",
    page: "studio",
    related: ["rack", "routing", "scenes", "sidechain"],
    body: [
      "Press F3 for the full-size mixer, or open Mixer under the timeline. Each channel has its fader, pan, mute, solo, sends and a strip: gate, EQ, compressor, effects, delay, reverb and limiter.",
      "Group channels puts several together. A group bus sends them through one bus with its own strip and effects. A VCA is one fader over all of theirs, and the balance between them stays. A link moves the others when you move one, and you choose what they share: level, pan, mute, solo or the strip.",
      "Marks on a channel, such as V1 or L2, show the groups it is in. Press one to open its group. Ungroup takes the group away and leaves the sound as it is.",
      "The master has a strip of its own and comes last, before the processing of the other pages.",
    ],
  },
  {
    id: "monitoring",
    group: "Devices",
    title: "Monitoring and listening level",
    page: "devices",
    related: ["calibration", "devices"],
    body: [
      "Monitoring shows the level of every speaker of the output as it is rendered, with the layout, the sample rate, the buffer and anything that was lost or clipped.",
      "Listening level sets how loud the speakers are driven. Dim turns it down by 20 dB for a conversation and back again. The level starts at full each time the application opens.",
      "Set reference keeps the present listening level for this output. Ref returns to it, so that every mix is judged equally loud. To set it with a sound level meter, play the level noise from Speaker calibration and turn the amplifier until the meter reads the level you work at, such as 79 dB C-weighted in a small room or 85 dB in a large one.",
      "On stereo, listen in mono, to one side alone, or with the sides swapped. On surround, S and M solo and mute single speakers.",
      "All of this changes what you hear. Meters, measurements and exports stay as they are.",
    ],
  },
  {
    id: "calibration",
    group: "Devices",
    title: "Speaker calibration",
    page: "devices",
    related: ["monitoring", "channeltest", "layout"],
    body: [
      "Calibration makes the speakers of a room arrive together and equally loud at the listening position. It belongs to the output it was made on, so headphones and loudspeakers each keep their own.",
      "Distance: measure from each speaker to where your head is, in metres. Nearer speakers are delayed to arrive with the farthest one, at a speed of sound of 343 m/s.",
      "Level: play the noise on a speaker, read a sound level meter at the listening position (C-weighted, slow) and type the reading. Do this for each speaker, then press Match levels. Louder speakers are turned down to the quietest. Trims only go down, so calibration never adds clipping.",
      "The noise is band-limited from 500 Hz to 2 kHz at −20 dBFS RMS, where the room matters least. The subwoofer gets 40 to 80 Hz. A trim you change while it plays is heard at once.",
      "Polarity turns a speaker over when its wiring is reversed. Polarity and routing under Hardware measurements checks the signal up to the output.",
      "Save keeps the calibration under a name, for a room or a seat. Choose a profile to use it on the output in use. Calibration is applied after the limiter and the meters, and never to an export.",
    ],
  },
  {
    id: "inputs",
    group: "Devices",
    title: "Inputs and recording delay",
    page: "devices",
    related: ["recording", "devices"],
    body: [
      "Inputs lists the microphones and interfaces Windows offers, with how many channels each has. The Studio records from any of them.",
      "Measure plays ten short chirps through the speakers and hears them with the input. It works best with the microphone near a speaker in a quiet room. The delay is kept for that input together with the output in use, and every new take is lined up with it.",
      "Measure again after changing the output, the input or the low-latency setting.",
    ],
  },
  {
    id: "hardware",
    group: "Devices",
    title: "Hardware measurements",
    page: "devices",
    related: ["channeltest", "calibration"],
    body: [
      "These tests play a signal and capture what reaches the output. Listening to the loopback, they check the digital path before the speakers. Pause playback first.",
      "Latency times clicks from writing to capture. Polarity and routing sends a click to each channel and checks that it arrives on the right one, the right way up. Sweep and impulse plays 20 Hz to 20 kHz and shows the response and the impulse.",
      "Your track plays six seconds of the loaded file and compares what came out with it. A match under 0.98 means that Windows or driver sound effects are changing the audio; switch them off in the Windows sound settings.",
      "Exclusive mode opens the output directly, past the Windows mixer, and checks that it keeps up. The sleep and resume watch checks that playback comes back after the computer sleeps.",
    ],
  },
  {
    id: "secondscreen",
    group: "Start",
    title: "Working on two screens",
    related: ["shortcuts", "mixing"],
    body: [
      "Second screen in the view bar opens another window for another display. It can show the mixer, the effects of a channel, routing, analysis, Spatial, EQ, DSP, Mastering, the library or Devices while the main window shows something else.",
      "The control bar is on both, so you can play, stop, seek and loop from either one. The sound goes to the output chosen in Devices.",
      "Channel FX shows the whole strip of one channel. Press Second screen in the title of a channel strip to send it there; while Channel FX is open, the FX keys of every mixer open their channel there. Over a mixer, drag the strip by its title to move it, and double-click the title to put it back.",
      "Both windows show the same work. A change in one appears in the other at once, and the shortcuts work in both.",
      "With a second display connected, the window opens there. Drag it wherever you like. Press the button again, or close the window, to return to one screen.",
    ],
  },
  {
    id: "shortcuts",
    group: "Reference",
    title: "Keyboard shortcuts",
    related: ["editing", "secondscreen"],
    body: [
      "Shortcuts work in both windows. While you type in a field, its keys belong to the field.",
    ],
  },
];

/** The headings of the Guide, in order. */
export const HELP_GROUPS = ["Start", "Spatial", "Processing", "Studio", "Devices", "Export", "Reference"];

/** Topics that hold every word of `query`, those that name it in the title first. */
export function searchHelp(query: string): HelpTopic[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return HELP;
  const text = (t: HelpTopic) => `${t.title} ${t.body.join(" ")}`.toLowerCase();
  const named = (t: HelpTopic) => words.every((w) => t.title.toLowerCase().includes(w));
  return HELP.filter((t) => words.every((w) => text(t).includes(w))).sort((a, b) => Number(named(b)) - Number(named(a)));
}

export const HELP_BY_ID: Record<string, HelpTopic> =
  Object.fromEntries(
    HELP.map((topic) => [topic.id, topic]),
  );
