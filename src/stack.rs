//! Keep enough of the thread stack free to unwind recursive shell operations.
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub(crate) const EXHAUSTED: &str = "shell stack space exhausted";

thread_local! {
    static BOTTOM: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn invalidate_bounds() {
    BOTTOM.set(None);
}

pub(crate) fn available() -> bool {
    // Leave room to report an error and drop the partially built syntax tree.
    const RESERVE: usize = 256 * 1024;
    let marker = 0u8;
    BOTTOM.with(|cached| {
        let bottom = cached.get().or_else(|| {
            let bottom = stack_bottom();
            cached.set(bottom);
            bottom
        });
        bottom.is_some_and(|bottom| (&raw const marker as usize).saturating_sub(bottom) >= RESERVE)
    })
}

#[cfg(target_os = "macos")]
fn stack_bottom() -> Option<usize> {
    // SAFETY: both calls inspect the live current thread.
    unsafe {
        let thread = libc::pthread_self();
        let top = libc::pthread_get_stackaddr_np(thread) as usize;
        top.checked_sub(libc::pthread_get_stacksize_np(thread))
    }
}

#[cfg(target_os = "linux")]
fn stack_bottom() -> Option<usize> {
    // SAFETY: initialize attributes for the live current thread and destroy
    // them exactly once after a successful pthread_getattr_np.
    unsafe {
        let mut attr = std::mem::MaybeUninit::uninit();
        if libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()) != 0 {
            return None;
        }
        let mut attr = attr.assume_init();
        let mut base = std::ptr::null_mut();
        let mut size = 0;
        let result = libc::pthread_attr_getstack(&attr, &mut base, &mut size);
        libc::pthread_attr_destroy(&mut attr);
        (result == 0).then_some(base as usize)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn stack_bottom() -> Option<usize> {
    // No stack-bounds query on this host. Budget a conservative amount
    // from the first check rather than disabling the recursion guard.
    let marker = 0u8;
    (&raw const marker as usize).checked_sub(512 * 1024)
}

// The worker's private JSON format nests containers faster than the AST nests
// commands. Guard its recursive AST edges against stack exhaustion instead of
// imposing serde_json's generic container-count limit on shell syntax.
pub(crate) fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    input: D,
) -> Result<T, D::Error> {
    if !available() {
        return Err(serde::de::Error::custom(EXHAUSTED));
    }
    T::deserialize(input)
}

pub(crate) fn serialize<T: Serialize, S: Serializer>(value: &T, out: S) -> Result<S::Ok, S::Error> {
    if !available() {
        return Err(serde::ser::Error::custom(EXHAUSTED));
    }
    value.serialize(out)
}
