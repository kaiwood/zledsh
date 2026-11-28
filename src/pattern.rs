use std::ffi::CString;

pub(crate) struct TextPattern(CString);

pub(crate) fn unescape(
    mut chars: impl Iterator<Item = (u8, bool)>,
) -> impl Iterator<Item = (u8, bool)> {
    std::iter::from_fn(move || {
        let (ch, quoted) = chars.next()?;
        Some(if ch == b'\\' && !quoted {
            chars.next().map_or((b'\\', true), |(ch, _)| (ch, true))
        } else {
            (ch, quoted)
        })
    })
}

impl TextPattern {
    pub(crate) fn compile(chars: impl Iterator<Item = (u8, bool)>) -> Result<Self, String> {
        let (pattern, _) = Self::encode(&unescape(chars).collect::<Vec<_>>())?;
        Ok(pattern)
    }

    pub(crate) fn encode(chars: &[(u8, bool)]) -> Result<(Self, bool), String> {
        let closing_bracket = chars
            .iter()
            .rposition(|&(ch, quoted)| ch == b']' && !quoted);
        let mut active = false;
        let mut encoded = Vec::new();
        for (i, &(ch, quoted)) in chars.iter().enumerate() {
            let unmatched_bracket = ch == b'[' && closing_bracket.is_none_or(|end| i >= end);
            active |= !quoted && !unmatched_bracket && matches!(ch, b'*' | b'?' | b'[');
            if unmatched_bracket
                || (quoted
                    && matches!(
                        ch,
                        b'*' | b'?' | b'[' | b']' | b'\\' | b'-' | b'!' | b'^' | b':' | b'=' | b'.'
                    ))
            {
                encoded.push(b'\\');
            }
            encoded.push(ch);
        }
        Ok((
            Self(CString::new(encoded).map_err(|_| "pattern contains a NUL byte")?),
            active,
        ))
    }

    pub(crate) fn trim<'a>(
        &self,
        value: &'a [u8],
        prefix: bool,
        longest: bool,
        locale: Option<&crate::locale::Locale>,
    ) -> &'a [u8] {
        let mut result = value;
        let widths = locale
            .map(|locale| locale.character_lengths(value))
            .filter(|widths| !widths.contains(&0))
            .unwrap_or_else(|| {
                // Malformed text has unspecified matching semantics. Preserve
                // the existing UTF-8/byte fallback in that case.
                crate::read_fields::units(value)
                    .map(|unit| unit.map_or(1, char::len_utf8))
                    .collect()
            });
        let boundaries = std::iter::once(0).chain(widths.into_iter().scan(0, |offset, width| {
            *offset += width;
            Some(*offset)
        }));
        for boundary in boundaries {
            let (left, right) = value.split_at(boundary);
            let (candidate, retained) = if prefix { (left, right) } else { (right, left) };
            if self.matches(candidate) {
                result = retained;
                if prefix != longest {
                    break;
                }
            }
        }
        result
    }

    pub(crate) fn matches(&self, text: &[u8]) -> bool {
        let pattern = self.0.as_bytes();
        // Some libcs retry in byte mode after a valid multibyte non-match.
        // Wildcard-only runs have no collation-dependent components, so
        // enforce their character width before delegating other patterns.
        if !text.is_ascii()
            && pattern.contains(&b'?')
            && pattern.iter().all(|byte| matches!(byte, b'?' | b'*'))
        {
            let widths = crate::locale::Locale::current_character_lengths(text);
            if !widths.contains(&0) {
                let required = pattern.iter().filter(|&&byte| byte == b'?').count();
                return widths.len() == required
                    || (pattern.contains(&b'*') && widths.len() >= required);
            }
        }
        let Ok(text) = CString::new(text) else {
            return false;
        };
        // SAFETY: both arguments are live NUL-terminated strings.
        unsafe { libc::fnmatch(self.0.as_ptr(), text.as_ptr(), 0) == 0 }
    }
}
