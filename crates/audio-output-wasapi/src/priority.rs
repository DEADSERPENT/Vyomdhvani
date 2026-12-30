/// Put the calling thread ahead of ordinary work: for the one that fills the buffer the player drains, so that an export, a freeze or a
/// busy computer never starves it.
pub fn ahead_of_ordinary_work() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: the pseudo handle of the current thread is always valid
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}
