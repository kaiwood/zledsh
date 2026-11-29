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
    fn no_op_edits_do_not_add_an_undo_entry() {
        let mut draft = Draft::new(b"ab".to_vec());
        draft.prepare_key(true);
        draft.prepare_key(false);
        assert!(!draft.undo());
    }
}
