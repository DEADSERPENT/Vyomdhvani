//! The ONLY unsafe/FFI module. Hand-written bindings for the small subset of the Steam Audio 4.8.1
//! C API we use (checked against vendor/steam-audio/include/phonon.h), resolved at runtime from
//! phonon.dll so a missing or broken SDK degrades gracefully instead of preventing startup.
//! No raw pointer or function pointer leaves this module's safe wrappers in `lib.rs`.

use std::ffi::c_void;
use std::os::raw::c_char;
use std::path::Path;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

pub const STEAMAUDIO_VERSION: u32 = (4 << 16) | (8 << 8) | 1;

pub const STATUS_SUCCESS: i32 = 0;
pub const SIMDLEVEL_AVX2: i32 = 3;
pub const HRTFTYPE_DEFAULT: i32 = 0;
pub const HRTFTYPE_SOFA: i32 = 1;
pub const HRTFNORMTYPE_NONE: i32 = 0;
pub const INTERP_BILINEAR: i32 = 1;
pub const SPEAKERLAYOUT_5_1: i32 = 3;
pub const SPEAKERLAYOUT_7_1: i32 = 4;

pub type Handle = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[repr(C)]
pub struct ContextSettings {
    pub version: u32,
    pub log_callback: *const c_void,
    pub allocate_callback: *const c_void,
    pub free_callback: *const c_void,
    pub simd_level: i32,
    pub flags: i32,
}

#[repr(C)]
pub struct AudioSettings {
    pub sampling_rate: i32,
    pub frame_size: i32,
}

#[repr(C)]
pub struct AudioBuffer {
    pub num_channels: i32,
    pub num_samples: i32,
    pub data: *mut *mut f32,
}

#[repr(C)]
pub struct HrtfSettings {
    pub kind: i32,
    pub sofa_file_name: *const c_char,
    pub sofa_data: *const u8,
    pub sofa_data_size: i32,
    pub volume: f32,
    pub norm_type: i32,
}

#[repr(C)]
pub struct BinauralEffectSettings {
    pub hrtf: Handle,
}

#[repr(C)]
pub struct BinauralEffectParams {
    pub direction: Vec3,
    pub interpolation: i32,
    pub spatial_blend: f32,
    pub hrtf: Handle,
    pub peak_delays: *mut f32,
}

#[repr(C)]
pub struct SpeakerLayout {
    pub kind: i32,
    pub num_speakers: i32,
    pub speakers: *mut Vec3,
}

#[repr(C)]
pub struct VirtualSurroundEffectSettings {
    pub speaker_layout: SpeakerLayout,
    pub hrtf: Handle,
}

#[repr(C)]
pub struct VirtualSurroundEffectParams {
    pub hrtf: Handle,
}

type ContextCreate = unsafe extern "system" fn(*mut ContextSettings, *mut Handle) -> i32;
type Release = unsafe extern "system" fn(*mut Handle);
type HrtfCreate =
    unsafe extern "system" fn(Handle, *mut AudioSettings, *mut HrtfSettings, *mut Handle) -> i32;
type BinauralCreate = unsafe extern "system" fn(
    Handle,
    *mut AudioSettings,
    *mut BinauralEffectSettings,
    *mut Handle,
) -> i32;
type BinauralApply = unsafe extern "system" fn(
    Handle,
    *mut BinauralEffectParams,
    *mut AudioBuffer,
    *mut AudioBuffer,
) -> i32;
type VsCreate = unsafe extern "system" fn(
    Handle,
    *mut AudioSettings,
    *mut VirtualSurroundEffectSettings,
    *mut Handle,
) -> i32;
type VsApply = unsafe extern "system" fn(
    Handle,
    *mut VirtualSurroundEffectParams,
    *mut AudioBuffer,
    *mut AudioBuffer,
) -> i32;
type Reset = unsafe extern "system" fn(Handle);

/// Resolved entry points. Fields are private; `lib.rs` only reaches them through the checked
/// methods below.
pub struct Api {
    module: HMODULE,
    context_create: ContextCreate,
    context_release: Release,
    hrtf_create: HrtfCreate,
    hrtf_release: Release,
    binaural_create: BinauralCreate,
    binaural_release: Release,
    binaural_reset: Reset,
    binaural_apply: BinauralApply,
    vs_create: VsCreate,
    vs_release: Release,
    vs_reset: Reset,
    vs_apply: VsApply,
}

// The library is only ever driven from one thread at a time per object (enforced by &mut in the
// safe layer); the function table itself is immutable.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

impl Drop for Api {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.module);
        }
    }
}

macro_rules! sym {
    ($module:expr, $name:literal) => {{
        let p = GetProcAddress($module, PCSTR(concat!($name, "\0").as_ptr()));
        match p {
            #[allow(clippy::missing_transmute_annotations)]
            // the target is the field this expands into, which is its own annotation
            Some(f) => std::mem::transmute(f),
            None => {
                let _ = FreeLibrary($module);
                return Err(format!(
                    "phonon.dll is missing the export '{}' (wrong SDK version?)",
                    $name
                ));
            }
        }
    }};
}

/// SHA-256 of the phonon.dll of Steam Audio 4.8.1 for Windows x64. A new version of the SDK brings a new one.
const GENUINE: &str = "ca3dbc01dbc24492717011e80f6a51404ca143ae344ca660971d2c983f1e058d";

/// The library is code that runs with everything the user may do, so only the very file that is shipped is loaded, wherever it lies.
fn genuine(path: &Path) -> Result<std::fs::File, String> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    const SHARE_READ: u32 = 1;
    const MOST: u64 = 256 << 20;
    let shown = path.display();
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(path)
        .map_err(|e| format!("could not load {shown}: {e}"))?;
    let mut bytes = Vec::new();
    (f.by_ref().take(MOST).read_to_end(&mut bytes))
        .map_err(|e| format!("could not load {shown}: {e}"))?;
    let mut hash = [0u8; 32];
    // SAFETY: both slices live through the call, and the output is as long as a SHA-256 is
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, &bytes, &mut hash) };
    let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    if status.is_err() || hex != GENUINE {
        return Err(format!(
            "{shown} is not the Steam Audio library that Vyomdhvani was made with, so it was not loaded"
        ));
    }
    Ok(f)
}

impl Api {
    pub fn load(path: &Path) -> Result<Self, String> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        // held open so that nobody can put another file in its place between the check and the load
        let _held = genuine(path)?;
        unsafe {
            let module = LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
                .map_err(|e| format!("could not load {}: {}", path.display(), e.message()))?;
            Ok(Self {
                module,
                context_create: sym!(module, "iplContextCreate"),
                context_release: sym!(module, "iplContextRelease"),
                hrtf_create: sym!(module, "iplHRTFCreate"),
                hrtf_release: sym!(module, "iplHRTFRelease"),
                binaural_create: sym!(module, "iplBinauralEffectCreate"),
                binaural_release: sym!(module, "iplBinauralEffectRelease"),
                binaural_reset: sym!(module, "iplBinauralEffectReset"),
                binaural_apply: sym!(module, "iplBinauralEffectApply"),
                vs_create: sym!(module, "iplVirtualSurroundEffectCreate"),
                vs_release: sym!(module, "iplVirtualSurroundEffectRelease"),
                vs_reset: sym!(module, "iplVirtualSurroundEffectReset"),
                vs_apply: sym!(module, "iplVirtualSurroundEffectApply"),
            })
        }
    }

    fn check(status: i32, what: &str) -> Result<(), String> {
        let name = match status {
            STATUS_SUCCESS => return Ok(()),
            1 => "failure",
            2 => "out of memory",
            3 => "initialisation error",
            _ => "unknown error",
        };
        Err(format!("Steam Audio {what} failed: {name} ({status})"))
    }

    /// # Safety: result must be released with `context_release`.
    pub unsafe fn context_create(&self) -> Result<Handle, String> {
        let mut settings = ContextSettings {
            version: STEAMAUDIO_VERSION,
            log_callback: std::ptr::null(),
            allocate_callback: std::ptr::null(),
            free_callback: std::ptr::null(),
            simd_level: SIMDLEVEL_AVX2,
            flags: 0,
        };
        let mut ctx: Handle = std::ptr::null_mut();
        Self::check(
            (self.context_create)(&mut settings, &mut ctx),
            "context creation",
        )?;
        if ctx.is_null() {
            Err("Steam Audio returned a null context".into())
        } else {
            Ok(ctx)
        }
    }

    pub unsafe fn context_release(&self, ctx: &mut Handle) {
        (self.context_release)(ctx);
    }

    /// `sofa`: the bytes of a validated SOFA file, or `None` for the built-in default HRTF.
    pub unsafe fn hrtf_create(
        &self,
        ctx: Handle,
        rate: i32,
        frame: i32,
        sofa: Option<&[u8]>,
    ) -> Result<Handle, String> {
        let mut audio = AudioSettings {
            sampling_rate: rate,
            frame_size: frame,
        };
        let mut hs = HrtfSettings {
            kind: if sofa.is_some() {
                HRTFTYPE_SOFA
            } else {
                HRTFTYPE_DEFAULT
            },
            sofa_file_name: std::ptr::null(),
            sofa_data: sofa.map_or(std::ptr::null(), |b| b.as_ptr()),
            sofa_data_size: sofa.map_or(0, |b| b.len() as i32),
            volume: 1.0,
            norm_type: HRTFNORMTYPE_NONE,
        };
        let mut hrtf: Handle = std::ptr::null_mut();
        Self::check(
            (self.hrtf_create)(ctx, &mut audio, &mut hs, &mut hrtf),
            "HRTF creation",
        )?;
        if hrtf.is_null() {
            Err("Steam Audio returned a null HRTF".into())
        } else {
            Ok(hrtf)
        }
    }

    pub unsafe fn hrtf_release(&self, h: &mut Handle) {
        (self.hrtf_release)(h);
    }

    pub unsafe fn binaural_create(
        &self,
        ctx: Handle,
        hrtf: Handle,
        rate: i32,
        frame: i32,
    ) -> Result<Handle, String> {
        let mut audio = AudioSettings {
            sampling_rate: rate,
            frame_size: frame,
        };
        let mut es = BinauralEffectSettings { hrtf };
        let mut fx: Handle = std::ptr::null_mut();
        Self::check(
            (self.binaural_create)(ctx, &mut audio, &mut es, &mut fx),
            "binaural effect creation",
        )?;
        if fx.is_null() {
            Err("Steam Audio returned a null binaural effect".into())
        } else {
            Ok(fx)
        }
    }

    pub unsafe fn binaural_release(&self, h: &mut Handle) {
        (self.binaural_release)(h);
    }

    pub unsafe fn binaural_reset(&self, h: Handle) {
        (self.binaural_reset)(h);
    }

    /// `direction` is a unit vector in Steam Audio's listener space (x right, y up, -z ahead).
    pub unsafe fn binaural_apply(
        &self,
        fx: Handle,
        hrtf: Handle,
        direction: Vec3,
        input: &mut AudioBuffer,
        output: &mut AudioBuffer,
    ) {
        let mut params = BinauralEffectParams {
            direction,
            interpolation: INTERP_BILINEAR,
            spatial_blend: 1.0,
            hrtf,
            peak_delays: std::ptr::null_mut(),
        };
        (self.binaural_apply)(fx, &mut params, input, output);
    }

    pub unsafe fn vs_create(
        &self,
        ctx: Handle,
        hrtf: Handle,
        layout: i32,
        rate: i32,
        frame: i32,
    ) -> Result<Handle, String> {
        let mut audio = AudioSettings {
            sampling_rate: rate,
            frame_size: frame,
        };
        let mut es = VirtualSurroundEffectSettings {
            speaker_layout: SpeakerLayout {
                kind: layout,
                num_speakers: 0,
                speakers: std::ptr::null_mut(),
            },
            hrtf,
        };
        let mut fx: Handle = std::ptr::null_mut();
        Self::check(
            (self.vs_create)(ctx, &mut audio, &mut es, &mut fx),
            "virtual surround creation",
        )?;
        if fx.is_null() {
            Err("Steam Audio returned a null virtual-surround effect".into())
        } else {
            Ok(fx)
        }
    }

    pub unsafe fn vs_release(&self, h: &mut Handle) {
        (self.vs_release)(h);
    }

    pub unsafe fn vs_reset(&self, h: Handle) {
        (self.vs_reset)(h);
    }

    pub unsafe fn vs_apply(
        &self,
        fx: Handle,
        hrtf: Handle,
        input: &mut AudioBuffer,
        output: &mut AudioBuffer,
    ) {
        let mut params = VirtualSurroundEffectParams { hrtf };
        (self.vs_apply)(fx, &mut params, input, output);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_that_was_changed_by_one_byte_or_is_another_is_not_loaded() {
        let dir = std::env::temp_dir().join(format!("vyom-phonon-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("phonon.dll");
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let shipped = [
            "app/src-tauri/resources/phonon.dll",
            "app/src-tauri/phonon.dll",
            "vendor/steamaudio/lib/windows-x64/phonon.dll",
        ];
        let mut cases = vec![b"MZ not a library".to_vec(), Vec::new()];
        if let Some(real) = shipped.iter().map(|s| root.join(s)).find(|p| p.is_file()) {
            assert!(genuine(&real).is_ok());
            let mut b = std::fs::read(real).unwrap();
            let middle = b.len() / 2;
            b[middle] ^= 1;
            cases.push(b);
        }
        for b in cases {
            std::fs::write(&p, b).unwrap();
            let e = Api::load(&p).err().unwrap();
            assert!(e.contains("not the Steam Audio library"), "{e}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
