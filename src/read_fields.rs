pub(crate) type Unit = Result<char, u8>;

pub(crate) fn units(bytes: &[u8]) -> impl Iterator<Item = Unit> + '_ {
    bytes.utf8_chunks().flat_map(|chunk| {
        chunk
            .valid()
            .chars()
            .map(Ok)
            .chain(chunk.invalid().iter().copied().map(Err))
    })
}

// Stop after count - 1 terminators; the last variable gets the original
// remainder, with only unescaped IFS whitespace trimmed at its ends.
pub(crate) fn split(mut input: &[(u8, bool)], delimiters: &[&[u8]], count: usize) -> Vec<Vec<u8>> {
    let separator = |input: &[(u8, bool)]| {
        delimiters.iter().find(|delimiter| {
            input.get(..delimiter.len()).is_some_and(|prefix| {
                prefix
                    .iter()
                    .zip(delimiter.iter())
                    .all(|(&(byte, escaped), &expected)| !escaped && byte == expected)
            })
        })
    };
    let is_white = |delimiter: &[u8]| matches!(delimiter, b" " | b"\t" | b"\n");
    let trim_start = |mut input: &[(u8, bool)]| {
        let mut count = 0;
        while let Some(delimiter) = separator(input).filter(|delimiter| is_white(delimiter)) {
            count += delimiter.len();
            input = &input[delimiter.len()..];
        }
        count
    };
    let text = |input: &[(u8, bool)]| input.iter().map(|&(byte, _)| byte).collect();
    let mut fields = Vec::with_capacity(count);
    for _ in 1..count {
        input = &input[trim_start(input)..];
        if input.is_empty() {
            break;
        }
        let end = (0..input.len())
            .find(|&offset| separator(&input[offset..]).is_some())
            .unwrap_or(input.len());
        fields.push(text(&input[..end]));
        input = &input[end..];
        input = &input[trim_start(input)..];
        if let Some(delimiter) = separator(input) {
            input = &input[delimiter.len()..];
        }
    }
    let start = trim_start(input);
    let end = input
        .iter()
        .rposition(|&(byte, escaped)| {
            escaped || !is_white(&[byte]) || !delimiters.contains(&&[byte][..])
        })
        .map_or(start, |offset| offset + 1);
    fields.push(text(&input[start..end]));
    fields.resize(count, Vec::new());
    fields
}
