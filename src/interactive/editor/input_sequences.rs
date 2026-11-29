use std::io::{self, BufRead};

use super::{Key, read_key_byte};
use crate::terminal_modes::TTY;

pub(super) fn read_vi_escape(input: &mut impl BufRead) -> io::Result<Key> {
    let mut fd = libc::pollfd {
        fd: TTY,
        events: libc::POLLIN,
        revents: 0,
    };
    if unsafe { libc::poll(&mut fd, 1, 25) } > 0 && fd.revents & libc::POLLIN != 0 {
        if input.fill_buf()?.first() == Some(&b'[') {
            return read_escape(input);
        }
        if let Some(byte) = read_key_byte(input)? {
            return Ok(Key::EscapeThen(byte));
        }
    }
    Ok(Key::Escape)
}

pub(super) fn read_escape(input: &mut impl BufRead) -> io::Result<Key> {
    match read_key_byte(input)? {
        Some(b'[' | b'O') => {}
        Some(b'b' | b'B') => return Ok(Key::PreviousWord),
        Some(b'f' | b'F') => return Ok(Key::NextWord),
        Some(b'd' | b'D') => return Ok(Key::KillWord),
        Some(8 | 127) => return Ok(Key::BackwardKillWord),
        Some(b'y' | b'Y') => return Ok(Key::YankPop),
        Some(b'.') => return Ok(Key::LastArgument),
        _ => return Ok(Key::Ignored),
    }
    let mut sequence = [0; 16];
    for index in 0..sequence.len() {
        let Some(byte) = read_key_byte(input)? else {
            return Ok(Key::Ignored);
        };
        sequence[index] = byte;
        if (0x40..=0x7e).contains(&byte) {
            return Ok(match &sequence[..=index] {
                b"A" => Key::Up,
                b"B" => Key::Down,
                b"C" => Key::Right,
                b"D" => Key::Left,
                b"H" | b"1~" => Key::Home,
                b"F" | b"4~" => Key::End,
                b"200~" => Key::Paste,
                b"3~" => Key::Delete,
                b"Z" => Key::BackTab,
                _ => Key::Ignored,
            });
        }
    }
    Ok(Key::Ignored)
}

pub(super) enum Paste {
    Text(Vec<u8>),
    Rejected,
    End,
}

pub(super) fn read_paste(input: &mut impl BufRead) -> io::Result<Paste> {
    const END: &[u8] = b"\x1b[201~";
    const LIMIT: usize = 64 * 1024;
    let mut bytes = Vec::new();
    let mut matched = 0;
    let mut rejected = false;
    while let Some(byte) = read_key_byte(input)? {
        if !rejected {
            if bytes.len() == LIMIT + END.len() {
                rejected = true;
            } else {
                bytes.push(byte);
            }
        }
        if byte == END[matched] {
            matched += 1;
        } else {
            matched = usize::from(byte == END[0]);
        }
        if matched == END.len() {
            if rejected {
                return Ok(Paste::Rejected);
            }
            bytes.truncate(bytes.len() - END.len());
            let Ok(text) = String::from_utf8(bytes) else {
                return Ok(Paste::Rejected);
            };
            if text
                .chars()
                .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
            {
                return Ok(Paste::Rejected);
            }
            return Ok(Paste::Text(
                text.replace("\r\n", "\n").replace('\r', "\n").into_bytes(),
            ));
        }
    }
    Ok(Paste::End)
}
