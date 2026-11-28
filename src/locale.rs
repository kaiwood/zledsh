use std::ffi::{CStr, CString};

unsafe extern "C" {
    fn zledsh_max_character_width() -> usize;

    fn zledsh_character_lengths(
        input: *const libc::c_char,
        len: usize,
        lengths: *mut usize,
    ) -> usize;
}

pub(crate) struct Locale(libc::locale_t);

impl Locale {
    pub(crate) fn new(ctype: &str, collate: &str) -> Option<Self> {
        let mut locale = Self(unsafe {
            libc::newlocale(libc::LC_ALL_MASK, c"C".as_ptr(), std::ptr::null_mut())
        });
        if locale.0.is_null() {
            return None;
        }
        for (mask, name) in [
            (libc::LC_CTYPE_MASK, ctype),
            (libc::LC_COLLATE_MASK, collate),
        ] {
            if name == "C" || name == "POSIX" {
                continue;
            }
            if let Ok(name) = CString::new(name) {
                // On success newlocale consumes the previous handle; on failure it does not.
                let next = unsafe { libc::newlocale(mask, name.as_ptr(), locale.0) };
                if !next.is_null() {
                    locale.0 = next;
                }
            }
        }
        Some(locale)
    }

    pub(crate) fn with<T>(&self, f: impl FnOnce() -> T) -> T {
        struct Restore(libc::locale_t);
        impl Drop for Restore {
            fn drop(&mut self) {
                unsafe {
                    libc::uselocale(self.0);
                }
            }
        }
        // The locale outlives the guard and only the current thread is affected.
        let previous = unsafe { libc::uselocale(self.0) };
        let _guard = (!previous.is_null()).then(|| Restore(previous));
        f()
    }

    pub(crate) fn character_lengths(&self, input: &[u8]) -> Vec<usize> {
        let mut lengths = vec![0; input.len()];
        let count = self.with(|| {
            // The C helper consumes at least one byte per output and keeps its own
            // conversion state. Both buffers are valid for input.len() elements.
            unsafe {
                zledsh_character_lengths(input.as_ptr().cast(), input.len(), lengths.as_mut_ptr())
            }
        });
        lengths.truncate(count);
        lengths
    }

    pub(crate) fn collate(left: &CStr, right: &CStr) -> std::cmp::Ordering {
        unsafe { libc::strcoll(left.as_ptr(), right.as_ptr()) }.cmp(&0)
    }
}

impl Drop for Locale {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                libc::freelocale(self.0);
            }
        }
    }
}

/// The syntax parser uses UTF-8 internally. In a single-byte locale, keep
/// non-ASCII source bytes opaque until quote removal and word expansion.
#[derive(Clone, Copy, Default, serde::Serialize, serde::Deserialize)]
pub(crate) enum SourceEncoding {
    #[default]
    Utf8,
    SingleByte,
}

impl SourceEncoding {
    const BYTE_BASE: u32 = 0xe000;

    pub(crate) fn startup() -> Self {
        let setting = ["LC_ALL", "LC_CTYPE", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|name| !name.is_empty()));
        let Some(name) = setting.filter(|name| !matches!(name.as_str(), "C" | "POSIX")) else {
            return Self::Utf8;
        };
        let Ok(name) = CString::new(name) else {
            return Self::Utf8;
        };
        let handle =
            unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
        if !handle.is_null() {
            let locale = Locale(handle);
            if locale.with(|| unsafe { zledsh_max_character_width() }) == 1 {
                return Self::SingleByte;
            }
        }
        Self::Utf8
    }

    pub(crate) fn encode(
        self,
        bytes: &[u8],
    ) -> Result<std::borrow::Cow<'_, str>, std::str::Utf8Error> {
        if matches!(self, Self::Utf8) || bytes.is_ascii() {
            return std::str::from_utf8(bytes).map(Into::into);
        }
        Ok(bytes
            .iter()
            .map(|&byte| {
                if byte.is_ascii() {
                    char::from(byte)
                } else {
                    char::from_u32(Self::BYTE_BASE + u32::from(byte)).unwrap()
                }
            })
            .collect::<String>()
            .into())
    }

    pub(crate) fn decode(self, text: &str) -> std::borrow::Cow<'_, [u8]> {
        if matches!(self, Self::Utf8) || text.is_ascii() {
            return text.as_bytes().into();
        }
        let mut bytes = Vec::with_capacity(text.len());
        for ch in text.chars() {
            if let Some(byte) = (ch as u32)
                .checked_sub(Self::BYTE_BASE)
                .and_then(|offset| u8::try_from(offset).ok())
            {
                bytes.push(byte);
            } else {
                bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        bytes.into()
    }

    pub(crate) fn read_line(
        self,
        input: &mut dyn std::io::BufRead,
        text: &mut String,
    ) -> std::io::Result<usize> {
        if matches!(self, Self::Utf8) {
            return input.read_line(text);
        }
        let mut bytes = Vec::new();
        let count = input.read_until(b'\n', &mut bytes)?;
        text.push_str(&self.encode(&bytes).expect("single-byte source"));
        Ok(count)
    }
}
