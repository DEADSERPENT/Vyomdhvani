# Engineering review: what was checked, what changed

Two reviews of the repository were worked through on 2026-12-16: a CI and architecture review, and a code-level review of the
sources. Every claim was checked against the code before anything was changed. This records each one: **Fixed** (with the test that
now holds it), **Disputed** (checked, and the code is right), **Documented** (a real limitation, now stated where it belongs), or
**Not done** (and why).

## Release blockers

| Claim | Result |
|---|---|
| Rust build fails on an unused import in `audio-graph/src/legacy.rs` | **Fixed.** The import was unused outside the tests; it now lives in the test module |
| `cargo-deny` rejects wildcard path dependencies | **Fixed.** The workspace crates are unpublished (`publish = false`) and `allow-wildcard-paths` is set; `cargo deny check` passes locally on all four checks |
| `cargo-deny` container job fails on a toolchain mismatch | **Changed, not yet observed in CI.** The job installs `cargo-deny` on the runner with the pinned toolchain instead of using the container action |
| `rustsec/audit-check` cannot create its check run | **Changed, not yet observed in CI.** The job now has `checks: write` |
| Nine `heapless` 0.8.0 unsoundness advisories | **Documented.** `heapless` is a dependency of `flacenc` 0.5.1 (the latest release), which calls only `Vec::new` and `Vec::from_slice`. All nine advisories (RUSTSEC-2026-0574 to 0582) concern other APIs (`Deque`, `IndexMap`, `spsc`, pools, `SortedLinkedList`, `HistoryBuf`) that nothing here reaches. Ignored by ID, with the reason, in `deny.toml` and in the audit job |
| Formatting and Clippy are non-blocking in CI | **Fixed.** The tree was formatted (128 files), Clippy is clean with `-D warnings`, and both are gates. Style lints that do not suit DSP inner loops are allowed once, with reasons, in `[workspace.lints.clippy]` |
| Tests that need ffmpeg, Steam Audio or the test music can skip silently | **Fixed for release.** `tools/release-gate.ps1` runs the whole suite with `VYOM_REQUIRE_SDK`, `VYOM_REQUIRE_TEST_AUDIO` and `VYOM_REQUIRE_FFMPEG` set, plus Clippy, `cargo deny`, the frontend checks, the accessibility audit and the visual check. Hosted runners still skip what they cannot have |
| WAV validation reads the whole file into memory | **Fixed.** `read_info` reads the 68-byte header and checks the length against the file size |
| Overwrite removes the old file before the rename | **Fixed.** The rename replaces the destination in one step, so a failure leaves the old file. Same for saved speaker layouts |
| WAV written one sample per `write_all` | **Fixed.** Encoded in 16 K-sample chunks |
| Binaries in the source tree | **Fixed.** `dist/` and the installer payload are no longer tracked and are ignored; they are build outputs |
| `Cargo.toml` says MIT OR Apache-2.0, `NOTICE.md` says all rights reserved | **Fixed.** Every crate inherits `license-file = "NOTICE.md"` and `publish = false`; `cargo-deny` treats them as private |
| Two-hour soak | **See below** |
| Clean-machine install | **Not done.** Needs a clean machine. The 25-step lifecycle test (`setup/test_lifecycle.ps1`) passes on this one |

## Real-time and engine

| Claim | Result |
|---|---|
| Moving a source in Objects mode allocates on the render thread | **Fixed.** The set-params path used a `Vec` and `Panner::gains` returned one. It now uses stack arrays and a non-allocating `Panner::gains_into`. `rt_alloc.rs` gained an Objects-mode test, which fails on the old code (400 allocation events) and passes on the new |
| Live mode swaps still use an equal-power crossfade (+3 dB on correlated material) | **Fixed.** Both crossfades in the live path are now linear, as the graph runner's already was |
| Endpoint underruns are not reported | **Fixed.** `Status.underruns` is the decoder's shortfalls plus the endpoint's missed periods |
| Upmix level, surround and decorrelation are applied unsmoothed; the LFE crossover never follows a change; bass management switches with a pop | **Fixed.** Live controls glide per sample; the LFE crossover moves without clearing filter state; bass management fades over 10 ms |
| A failed `build` discards the loaded track | **Fixed.** Every operation that rebuilds the output now restores the previous settings and rebuilds the previous output if the new one cannot be opened. Test: an endpoint that cannot be opened leaves the track playing |
| Visiting a headphone mode folds a 5.1 choice down to stereo for good | **Fixed.** The layout the user asked for is kept separate from the layout the pipeline renders. Test: 5.1, virtual surround, back to 5.1 |
| Virtual surround yaw whips round the long way across ±180° | **Fixed.** Smoothing takes the shortest arc. Unit-tested |
| Limiter running sum drifts over long sessions | **Fixed.** Recomputed exactly once per lap of the window. The per-sample window minimum is still O(N); at 192 kHz that is a cost, not an error |
| Exclusive-mode integer output truncates with no dither | **Fixed.** It uses the export's quantiser with TPDF dither. Playback never uses exclusive mode; the hardware measurements do |
| VBAP hull is O(N⁴) and accepts overlapping coplanar triangles | **Fixed.** Incremental convex hull. A cube, 7.1.4 and a dome give exactly 2n−4 distinct faces; 250 speakers triangulate in milliseconds |
| BS.1770 RLB numerator is not divided by a0 | **Disputed.** The reference implementations (libebur128, and ffmpeg's `ebur128` that the tests compare against) also use the numerator `[1, −2, 1]` with the denominator normalised. Measured within 0.03 LU of ffmpeg on three real tracks |
| Custom-array export and offline render hold whole buffers | **Partly fixed.** The limiter runs in place and the bed is freed before it. The render itself is still a whole buffer; see Known design debts in `architecture.md` |
| Two mute states in `audio-core` | **Documented.** They are combined with AND on purpose |
| Automation ramps are quantised to 32 frames | **Documented.** Stated with its size (0.67 ms at 48 kHz) in `graph-engine.md` |

## Frontend

| Claim | Result |
|---|---|
| Export page shows a custom array while Objects mode is rendered | **Fixed.** It now asks `activeCustomLayout` |
| Size estimate counts two channels for any custom array | **Fixed and tested** |
| Bench says "Virtual 5.1" for virtual 7.1 | **Fixed** |
| Filter plot assumes 48 kHz | **Fixed.** Uses the engine's output rate |
| Spectrogram rebuilds 61 K pixels per frame, even paused | **Fixed.** One column per spectrum frame; it does not redraw when paused |
| Three.js geometries and textures never disposed | **Fixed** (`useDispose`) |
| A throttled send can land after a preset and undo it | **Fixed.** Loading a preset cancels the pending sends |
| Unescaped backslashes in mock paths | **Fixed** |
| "Headphone Natural" switches on a 1:1 compressor to add gain | **Fixed.** Venues carry an output gain; the compressor is no longer touched, and the browser preview matches |
| `@react-three/drei` brings in large unused packages | **Not done.** `Html` has no small replacement; the bundle is tree-shaken, the cost is `node_modules` and the notices file |

## Installer and repository

| Claim | Result |
|---|---|
| Artificial splash delays (3.2 s and 3.6 s) and a paced 11 s install | **Fixed.** Progress is real. The splash stays 0.7 s at most, only so it does not flash |
| Setup starts PowerShell with the execution policy bypassed | **Fixed.** Process list and `WM_CLOSE` for the running app, `IShellLinkW` for shortcuts, `WinVerifyTrust` for the WebView2 bootstrapper. Covered by the lifecycle test and unit tests |
| WebView2 bootstrapper is fetched to a fixed name and run unchecked | **Fixed.** Private folder, signature verified before it runs |
| File associations do not survive Windows' UserChoice | **Fixed.** The app registers Capabilities and RegisteredApplications and appears under Default apps (checked in the lifecycle test) |
| Orphaned `installer.nsi`; duplicated `art.js` | **Fixed.** Deleted; the setup window's copy is made from the application's at build time |
| Leftover `hw-ui-check*.mjs` scripts | **Deleted** |
| Dead and stub crates | **Partly done.** Three unused wrappers are in `experimental/`. `ambisonics`, `spatial-engine` and `plugin-host` are real, tested libraries and stay, labelled as having no caller |
| `audio-core` and `audio-graph` run two graph runtimes | **Documented.** One runtime, two sets of stage wrappers; see Known design debts |
| Process-global HRTF selection | **Documented**, not changed |
| Documentation drift (inventory contradicting itself, `SOAK_RESULT`, "10-band", "Shared mode only", "SOFA not implemented") | **Fixed** |

## Not built (product work, not defects)

Source distance and paths, an automation timeline, live playback to a custom array, FLAC for custom arrays, a user-editable graph,
out-of-process plugin hosting, Ambisonics in the application, personalised HRTF and head tracking, room modelling, physical 5.1 and 7.1
verification, Windows 10, sleep and resume, and code signing.

## The two-hour soak

`cargo test --release -p audio-core --test soak soak -- --ignored --nocapture` with `VYOM_SOAK_AUDIO_SECS=7200`. See the result recorded
in `graph-engine.md`. It renders audio as fast as the machine allows, so it proves the graph, the swaps and the automation, not the
device or the clock over real time.
