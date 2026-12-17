# Experimental

Crates that are not part of the build. Each one is a thin wrapper or an unused utility that nothing in the application calls, parked
here so the workspace builds only what ships.

| Crate | What it is |
|---|---|
| `audio-buffer` | Interleaved and planar buffer views |
| `audio-dynamics` | Re-export of the compressor and limiter that live in `audio-dsp` |
| `audio-effects` | Re-export of the effects rack that lives in `audio-dsp` |

To use one again, move it back to `crates/`, add it to `members` and to `[workspace.dependencies]` in the root `Cargo.toml`, and give it a caller.
