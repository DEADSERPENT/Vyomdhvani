# Audio interface system

How the audio controls in `frontend/src/controls/` are built, what they promise, and how that is checked. The
control specification is `Professional Audio UI Control Design Specification.md`; this document describes what
exists in the code.

## Scope

Vyomdhvani is a player and spatial-audio workstation, so a control exists only where the engine has the parameter.
There is no mixer, channel strip, send or clip gain, because there are no tracks to attach them to.

| Spec control | Where it is | Notes |
|---|---|---|
| 01 Rotary knob | `Knob`, `ParamKnob` | Every effects-rack, output, spatial-mode and object parameter |
| 02 Linear fader | `Fader`, `ParamFader` | Output gain; console dB law for -90..+6, plain dB scale for a trim range |
| 03 VU meter | `VuMeter` | Reads the engine's measured RMS, 300 ms VU ballistics |
| 04 Peak meter | `PeakMeter` | Per channel, peak hold, latching clip lamp, click to clear |
| 05 Bypass switch | `BypassSwitch` | Effects chain, every rack stage, filters, limiter |
| 08 Spectrum analyser | `SpectrumAnalyzer` | Mastering: output and source, hover, zoom, averaging, peak hold, freeze |
| 09 EQ band selector | `EqBandSelector` | Equaliser |
| 12 Gain-reduction meter | `GainReductionMeter` | Limiter and compressor, both measured by the engine |
| 13 Wet/dry | `WetDry` (via `ParamKnob`) | Every mix control |
| 28 Precision numeric entry | `NumericField`, `ReadoutEntry` | EQ band table, and the readout of every knob and fader |

Controls 06, 10, 22, 26 and 29 are not built as separate controls because the engine has nothing behind them
(no balance, no filter resonance, no automation, no modulation routing). The existing A/B toggle, EQ response graph,
transport, waveform, graph view, speaker-layout editor, preset and venue pickers already cover 07, 14, 15, 17, 20,
23, 24, 25, 27 and 29.

## Layers

1. **Design tokens** (`tokens.ts`): sizes, drag span, fine ratio, meter floor, hold and fall rates, meter zones,
   state timing. Numeric tokens are published as `--ctl-*` custom properties at start-up (`applyControlTokens`);
   colours stay in the theme (`--color-*`) and are named by role.
2. **Parameter registry** (`params.ts`): one entry per adjustable parameter, see below.
3. **Controls** (`Knob`, `Fader`, `Meters`, `Switches`, `NumericEntry`, `SpectrumAnalyzer`): draw from the tokens and
   share one interaction model (`useAdjust.ts`) and the maths in `scales.ts`.
4. **Registry-bound controls** (`ParamKnob`, `ParamFader`): a screen names a parameter id; range, default, unit,
   scale, precision and hint come from the registry. A test fails if a screen uses `Knob`, `Fader` or `Slider` with
   numbers of its own.

## Parameter registry

Each parameter has: id, label, min, max, default, unit, taper (linear or logarithmic), step, decimals, `apply`,
`signed`, `bipolar`, `blend`, `smoothed`, an optional `engine` range and a hint.

- **Defaults** are read from `fxDefaults.json` (compared with the Rust `FxSettings::OFF` by a Rust test), the store's
  default params and modes, and `OBJECT_LIMITS`. They are not retyped.
- **Validation** (`validate`): a finite number is clamped to the range; anything else becomes the default.
- **Engine bounds**: where the Rust effects code clamps a value, the registry states the same range and a test reads
  `crates/audio-dsp/src/fx.rs` and compares them. The UI range must sit inside it.
- **`apply`** says how the engine takes a change, taken from `audio-engine`:
  - `live`: a lock-free command to the render thread (`setParams`, or a same-kind mode update).
  - `crossfade`: a new chain is prepared off the render thread and faded in (a different kind of mode).
  - `rebuild`: the output layout changes (speaker layout, objects target), so the stream is rebuilt at the same
    position.
- **`smoothed`**: the engine ramps the parameter, so a jump cannot click.

## Interaction model

Identical for every rotary control and fader:

- Drag vertically; Shift or Ctrl for fine (8x slower); wheel; arrows (step), Page keys (a tenth of the travel),
  Home and End; double-click or Backspace to reset; right-click, Enter, F2 or a click on the readout to type a value.
- A drag works in normalised space, so a logarithmic parameter feels even across its range. Results snap to the
  parameter's step (to a tenth of it in fine mode).
- Typed entry understands units (`2.5k`, `35 %`, `-6 dB`), clamps to the range, rejects text that is not a number
  and keeps editing, confirms on Enter and cancels on Escape.
- Double-click is detected on pointer-down, because cancelling the pointer-down suppresses the browser's own click
  counting. Two quick drags are not read as a double-click: only a press that did not move counts.
- Focus is visible on every control; each exposes `role="slider"` or `role="switch"` with range and value text.

## Real-time contract

The interface never touches the render thread.

- Parameter changes go through `pushParams` and `pushMode` in the store: throttled to 25 per second with a trailing
  send, serialised, and delivered to the engine as a lock-free command. Nothing in the UI takes a lock the audio
  callback takes or allocates on its behalf.
- Telemetry flows the other way: the render thread writes atomics (`Meters`: per-channel peaks, RMS sums, limiter and
  compressor reduction), the control thread reads them about 30 times a second, and the meters read the latest
  status inside the animation frame. No audio samples cross the process boundary.
- Per-channel RMS is accumulated on the render thread with a compare-and-swap loop over fixed storage allocated when
  the meters are created, so a read between a load and a store can be neither lost nor doubled.
- The compressor's reduction is published from the effects chain after each block with one atomic maximum.

## Undo and redo

Parameter-edit history in `lib/history.ts` (pure) and the store (`undo`, `redo`, `gesture`).

- A snapshot is the user's settings: engine parameters and the spatial mode. Telemetry is never recorded.
- Edits of the same parameter in quick succession (700 ms) are one step; a pointer drag is one step however long
  the pointer rests (`gesture` is held between pointer-down and pointer-up). A different parameter, or a pause, starts
  a new step. Loading a preset is always its own step.
- 200 steps are kept. A new edit after an undo discards the redo branch. Opening a session clears the history.
- Ctrl+Z, Ctrl+Y and Ctrl+Shift+Z, and the Undo and Redo buttons in the header. Text fields keep the browser's own
  undo. On the Spatial page, while a custom speaker array is the thing being edited, Ctrl+Z goes to the array
  editor's own history.
- Applying a snapshot uses the same throttled, serialised path as an edit. A change of mode kind or output layout
  goes through the rebuild path and shows the busy state; a same-kind change is a live update. A comparison (A/B) is
  left first, so the original is never edited by mistake.
- Remembered per-mode settings are updated with the snapshot, and object lists are fitted to the loaded file.

## Checks

| Check | Where |
|---|---|
| Scale maths, fader law, ballistics | `controls/scales.test.ts` |
| Registry well-formed, covers every effects-rack setting, defaults, engine bounds against the Rust clamps, units | `controls/params.test.ts` |
| Tokens published, used by the controls, meter zones, theme roles | `controls/tokens.test.ts` |
| Control behaviour: bounds, keyboard, drag, fine, reset, typed entry, invalid input, wheel, log scale, disabled | `controls/controls.test.tsx` |
| History rules | `lib/history.test.ts` |
| Undo and redo through the store and the simulated engine, including mode rebuilds | `lib/undo.test.ts` |
| Accessibility (axe, keyboard focus) on every page | `scripts/a11y-audit.mjs` |
| Visual regression of the static controls | `scripts/control-visual.mjs` (baselines in `scripts/baselines/`) |
| Meter and reduction storage in the engine | `crates/audio-dsp` tests |

Run: `npm test`, then with the preview running (`npm run dev -- --port 1421`)
`node scripts/a11y-audit.mjs http://127.0.0.1:1421` and `node scripts/control-visual.mjs`. After an intended visual
change, `node scripts/control-visual.mjs --update` rewrites the baselines.
