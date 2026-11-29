use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;

use crate::runtime::Invocation;

pub(super) fn edit_draft(
    shell: &mut Invocation<'_>,
    draft: &[u8],
    vi: bool,
) -> io::Result<Option<Vec<u8>>> {
    const LIMIT: u64 = 1024 * 1024;
    if draft.len() as u64 > LIMIT {
        return Err(io::Error::other("draft is too large"));
    }
    let directory = tempfile::tempdir()?;
    let mut file = tempfile::NamedTempFile::new_in(directory.path())?;
    file.write_all(draft)?;
    file.flush()?;
    let editor = if vi {
        "vi".into()
    } else {
        shell
            .variable("VISUAL")
            .filter(|editor| !editor.is_empty())
            .or_else(|| shell.variable("EDITOR").filter(|editor| !editor.is_empty()))
            .unwrap_or_else(|| "vi".into())
    };
    let path = file
        .path()
        .to_str()
        .ok_or_else(|| io::Error::other("draft path is not UTF-8"))?;
    if !shell.run_editor(&[editor, path.into()]) {
        return Ok(None);
    }
    // Some editors replace the file on save. Reopen the path in the private directory.
    let mut edited = Vec::new();
    let edited_file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file.path())?;
    if !edited_file.metadata()?.is_file() {
        return Err(io::Error::other("edited draft is not a regular file"));
    }
    edited_file.take(LIMIT + 1).read_to_end(&mut edited)?;
    if edited.len() as u64 > LIMIT
        || !std::str::from_utf8(&edited).is_ok_and(|text| {
            text.chars()
                .all(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        })
    {
        return Err(io::Error::other("edited draft contains unsupported text"));
    }
    if edited.last() == Some(&b'\n') {
        edited.pop();
    }
    Ok(Some(edited))
}
