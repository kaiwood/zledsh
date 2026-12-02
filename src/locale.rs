use std::ffi::{CStr, CString};

unsafe extern "C" {
    fn zledsh_utf8_codeset() -> libc::c_int;
    fn zledsh_control_bytes(
        control: libc::c_uint,
        output: *mut libc::c_char,
        capacity: usize,
    ) -> usize;

    fn zledsh_character_lengths(
        input: *const libc::c_char,
        len: usize,
        lengths: *mut usize,
        blanks: *mut u8,
    ) -> usize;
}

pub(crate) struct Locale(libc::locale_t);

impl Locale {
    pub(crate) fn category(mask: libc::c_int, name: &str) -> Option<Self> {
        let name = CString::new(name).ok()?;
        let handle = unsafe { libc::newlocale(mask, name.as_ptr(), std::ptr::null_mut()) };
        (!handle.is_null()).then(|| Self(handle))
    }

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

    pub(crate) fn is_utf8(&self) -> bool {
        self.with(|| unsafe { zledsh_utf8_codeset() }) != 0
    }

    pub(crate) fn character_lengths(&self, input: &[u8]) -> Vec<usize> {
        self.with(|| Self::current_character_lengths(input))
    }

    pub(crate) fn current_character_lengths(input: &[u8]) -> Vec<usize> {
        let mut lengths = vec![0; input.len()];
        // The helper consumes at least one byte per output; both buffers
        // have enough space for input.len() elements.
        let count = unsafe {
            zledsh_character_lengths(
                input.as_ptr().cast(),
                input.len(),
                lengths.as_mut_ptr(),
                std::ptr::null_mut(),
            )
        };
        lengths.truncate(count);
        lengths
    }

    pub(crate) fn push_control(
        &self,
        control: u8,
        output: &mut Vec<u8>,
    ) -> Result<(), &'static str> {
        let mut bytes = [0; 64];
        let count = self.with(|| unsafe {
            zledsh_control_bytes(control.into(), bytes.as_mut_ptr().cast(), bytes.len())
        });
        if count == 0 {
            return Err("named dollar-single quote escape is not representable in LC_CTYPE");
        }
        output.extend_from_slice(&bytes[..count]);
        Ok(())
    }

    pub(crate) fn collate(left: &CStr, right: &CStr) -> std::cmp::Ordering {
        unsafe { libc::strcoll(left.as_ptr(), right.as_ptr()) }.cmp(&0)
    }
}

/// Split native bytes without turning malformed bytes into replacement characters.
pub(crate) fn characters<'a>(
    input: &'a [u8],
    locale: Option<&Locale>,
) -> impl Iterator<Item = &'a [u8]> {
    let widths = locale
        .filter(|_| !input.is_ascii())
        .map_or_else(Vec::new, |locale| locale.character_lengths(input));
    widths
        .into_iter()
        .chain(std::iter::repeat(1))
        .scan(input, |tail, width| {
            if tail.is_empty() {
                return None;
            }
            let (character, rest) = tail.split_at(width.max(1));
            *tail = rest;
            Some(character)
        })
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

/// Keep native source bytes opaque in the UTF-8 parser. In particular, a
/// multibyte character can contain a byte that looks like a shell operator.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) enum SourceEncoding {
    #[default]
    Utf8,
    Posix,
    Locale {
        name: std::rc::Rc<str>,
        utf8: bool,
    },
}

impl SourceEncoding {
    const BYTE_BASE: u32 = 0xe000;
    const BLANK_BASE: u32 = 0xe100;
    const TRAIL_BASE: u32 = 0xe200;

    pub(crate) fn startup() -> Self {
        let setting = ["LC_ALL", "LC_CTYPE", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|name| !name.is_empty()));
        let Some(name) = setting else {
            return Self::Utf8;
        };
        if matches!(name.as_str(), "C" | "POSIX") {
            return Self::Posix;
        }
        let Some(locale) = Locale::category(libc::LC_CTYPE_MASK, &name) else {
            return Self::Utf8;
        };
        Self::Locale {
            name: name.into(),
            utf8: locale.is_utf8(),
        }
    }

    pub(crate) fn uses_utf8(&self) -> bool {
        matches!(self, Self::Utf8 | Self::Locale { utf8: true, .. })
    }

    pub(crate) fn transports_bytes(&self) -> bool {
        !matches!(self, Self::Utf8)
    }

    pub(crate) fn blank_marker(ch: char) -> bool {
        (Self::BLANK_BASE..Self::TRAIL_BASE).contains(&(ch as u32))
    }

    pub(crate) fn trail_marker(ch: char) -> bool {
        (Self::TRAIL_BASE..Self::TRAIL_BASE + 256).contains(&(ch as u32))
    }

    pub(crate) fn encode<'a>(
        &self,
        bytes: &'a [u8],
    ) -> Result<std::borrow::Cow<'a, str>, std::str::Utf8Error> {
        if bytes.is_ascii() {
            return std::str::from_utf8(bytes).map(Into::into);
        }
        let (name, utf8) = match self {
            Self::Utf8 => return std::str::from_utf8(bytes).map(Into::into),
            Self::Posix => {
                // XBD 6.2: each byte is one character, independent of libc's
                // C-locale decoder. Only ASCII space and tab are blanks.
                let text: String = bytes
                    .iter()
                    .map(|&byte| {
                        if byte.is_ascii() {
                            char::from(byte)
                        } else {
                            char::from_u32(Self::BYTE_BASE + u32::from(byte)).unwrap()
                        }
                    })
                    .collect();
                return Ok(text.into());
            }
            Self::Locale { name, utf8 } => (name, utf8),
        };
        let Some(locale) = Locale::category(libc::LC_CTYPE_MASK, name) else {
            return std::str::from_utf8(bytes).map(Into::into);
        };
        if *utf8 {
            std::str::from_utf8(bytes)?;
        }
        let mut widths = vec![0; bytes.len()];
        let mut blanks = vec![0; bytes.len()];
        let count = locale.with(|| unsafe {
            zledsh_character_lengths(
                bytes.as_ptr().cast(),
                bytes.len(),
                widths.as_mut_ptr(),
                blanks.as_mut_ptr(),
            )
        });
        let mut text = String::with_capacity(bytes.len());
        let mut remaining = bytes;
        for (width, blank) in widths.into_iter().zip(blanks).take(count) {
            let (character, rest) = remaining.split_at(width.max(1));
            remaining = rest;
            if let [byte] = character {
                if byte.is_ascii() {
                    text.push(char::from(*byte));
                    continue;
                }
            }
            text.extend(character.iter().enumerate().map(|(index, &byte)| {
                let base = if index != 0 {
                    Self::TRAIL_BASE
                } else if blank != 0 {
                    Self::BLANK_BASE
                } else {
                    Self::BYTE_BASE
                };
                char::from_u32(base + u32::from(byte)).unwrap()
            }));
        }
        Ok(text.into())
    }

    pub(crate) fn push_decoded(&self, bytes: &mut Vec<u8>, ch: char) {
        if self.transports_bytes()
            && (Self::BYTE_BASE..Self::TRAIL_BASE + 256).contains(&(ch as u32))
        {
            bytes.push(ch as u32 as u8);
            return;
        }
        bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
    }

    pub(crate) fn decode<'a>(&self, text: &'a str) -> std::borrow::Cow<'a, [u8]> {
        if !self.transports_bytes() || text.is_ascii() {
            return text.as_bytes().into();
        }
        let mut bytes = Vec::with_capacity(text.len());
        for ch in text.chars() {
            self.push_decoded(&mut bytes, ch);
        }
        bytes.into()
    }

    pub(crate) fn read_line(
        &self,
        input: &mut dyn std::io::BufRead,
        text: &mut String,
    ) -> std::io::Result<usize> {
        if !self.transports_bytes() {
            return input.read_line(text);
        }
        let mut bytes = Vec::new();
        let count = input.read_until(b'\n', &mut bytes)?;
        text.push_str(
            &self
                .encode(&bytes)
                .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?,
        );
        Ok(count)
    }
}
