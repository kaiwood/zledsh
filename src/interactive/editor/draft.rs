use std::collections::VecDeque;

type Snapshot = (Vec<u8>, usize);

pub(super) struct Draft {
    pub(super) line: Vec<u8>,
    pub(super) cursor: usize,
    undo: VecDeque<Snapshot>,
    before_edit: Option<Snapshot>,
}

impl Draft {
    pub(super) fn new(line: Vec<u8>) -> Self {
        Self {
            cursor: line.len(),
            line,
            undo: VecDeque::new(),
            before_edit: None,
        }
    }

    pub(super) fn insert_byte(&mut self, byte: u8) {
        self.line.insert(self.cursor, byte);
        self.cursor += 1;
    }

    pub(super) fn insert_bytes(&mut self, bytes: &[u8]) {
        self.line
            .splice(self.cursor..self.cursor, bytes.iter().copied());
        self.cursor += bytes.len();
    }

    pub(super) fn backspace(&mut self) {
        let start = previous_char(&self.line, self.cursor);
        self.line.drain(start..self.cursor);
        self.cursor = start;
    }

    pub(super) fn delete_forward(&mut self) {
        let end = next_char(&self.line, self.cursor);
        self.line.drain(self.cursor..end);
    }

    pub(super) fn prepare_key(&mut self, edits_draft: bool) {
        if let Some(before) = self
            .before_edit
            .take()
            .filter(|(text, _)| *text != self.line)
        {
            self.undo.push_back(before);
            if self.undo.len() > 32 {
                self.undo.pop_front();
            }
        }
        if edits_draft {
            if self.line.len() > 64 * 1024 {
                self.clear_undo();
            } else if std::str::from_utf8(&self.line).is_ok() {
                self.before_edit = Some((self.line.clone(), self.cursor));
            }
        }
    }

    pub(super) fn undo(&mut self) -> bool {
        let Some(previous) = self.undo.pop_back() else {
            return false;
        };
        (self.line, self.cursor) = previous;
        true
    }

    pub(super) fn clear_undo(&mut self) {
        self.undo.clear();
    }
}

pub(super) fn previous_char(line: &[u8], cursor: usize) -> usize {
    let mut index = cursor.saturating_sub(1);
    while index > 0 && line[index] & 0xc0 == 0x80 {
        index -= 1;
    }
    index
}

pub(super) fn next_char(line: &[u8], cursor: usize) -> usize {
    let mut index = (cursor + 1).min(line.len());
    while index < line.len() && line[index] & 0xc0 == 0x80 {
        index += 1;
    }
    index
}

#[cfg(test)]
mod tests {
    use super::Draft;

    #[test]
    fn undo_restores_the_bytes_and_cursor_before_insertion() {
        let mut draft = Draft::new(b"ab".to_vec());
        draft.cursor = 1;
        draft.prepare_key(true);
        draft.insert_byte(b'x');
        assert_eq!(draft.line, b"axb");
        assert_eq!(draft.cursor, 2);

        draft.prepare_key(false);
        assert!(draft.undo());
        assert_eq!(draft.line, b"ab");
        assert_eq!(draft.cursor, 1);
    }

    #[test]
    fn deletion_respects_multibyte_characters() {
        let mut draft = Draft::new("aé界z".as_bytes().to_vec());
        draft.cursor = "aé".len();
        draft.delete_forward();
        assert_eq!(draft.line, "aéz".as_bytes());
        assert_eq!(draft.cursor, "aé".len());

        draft.backspace();
        assert_eq!(draft.line, b"az");
        assert_eq!(draft.cursor, 1);
    }

    #[test]
    fn multiline_insertion_advances_the_cursor_and_backspace_joins_lines() {
        let mut draft = Draft::new(b"ab".to_vec());
        draft.cursor = 1;
        draft.insert_bytes(b"x\ny");
        assert_eq!(draft.line, b"ax\nyb");
        assert_eq!(draft.cursor, 4);

        draft.cursor -= 1;
        draft.backspace();
        assert_eq!(draft.line, b"axyb");
        assert_eq!(draft.cursor, 2);
    }

    #[test]
    fn no_op_edits_do_not_add_an_undo_entry() {
        let mut draft = Draft::new(b"ab".to_vec());
        draft.prepare_key(true);
        draft.prepare_key(false);
        assert!(!draft.undo());
    }
}
