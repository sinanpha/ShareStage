/// Pure, OS-independent single-line text input state supporting UTF-8 and Vietnamese IME composition.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextInputState {
    pub value: String,
    pub cursor: usize,
    pub selection: Option<(usize, usize)>,
    pub ime_composition: Option<String>,
    pub focused: bool,
}

fn snap_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

impl TextInputState {
    fn normalized_selection(&self) -> Option<(usize, usize)> {
        self.selection
            .map(|(a, b)| {
                let sa = snap_char_boundary(&self.value, a);
                let sb = snap_char_boundary(&self.value, b);
                if sa <= sb {
                    (sa, sb)
                } else {
                    (sb, sa)
                }
            })
            .filter(|(a, b)| a < b)
    }

    fn replace_selection_with(&mut self, text: &str) {
        if let Some((start, end)) = self.normalized_selection() {
            self.selection = None;
            self.value.replace_range(start..end, text);
            self.cursor = start + text.len();
        } else {
            self.selection = None;
            let pos = snap_char_boundary(&self.value, self.cursor);
            self.value.insert_str(pos, text);
            self.cursor = pos + text.len();
        }
    }

    /// Inserts a printable character at the cursor (replacing any active selection).
    pub fn insert_char(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        self.ime_composition = None;
        let mut buf = [0u8; 4];
        let s = c.encode_utf8(&mut buf);
        self.replace_selection_with(s);
    }

    /// Updates the active IME composition string (e.g., Telex/VNI pre-edit buffer).
    pub fn set_ime_composition(&mut self, comp: String) {
        let clean: String = comp.chars().filter(|c| !c.is_control()).collect();
        self.ime_composition = if clean.is_empty() { None } else { Some(clean) };
    }

    /// Clears the active IME composition string without modifying `value`.
    pub fn clear_ime_composition(&mut self) {
        self.ime_composition = None;
    }

    /// Commits a finalized IME result string at the cursor (replacing any active selection).
    pub fn commit_ime_result(&mut self, text: String) {
        self.ime_composition = None;
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.replace_selection_with(&clean);
    }

    /// Deletes the active selection or the single UTF-8 scalar value before the cursor.
    pub fn backspace(&mut self) {
        if let Some(mut comp) = self.ime_composition.take() {
            comp.pop();
            if !comp.is_empty() {
                self.ime_composition = Some(comp);
            }
            return;
        }
        if let Some((start, end)) = self.normalized_selection() {
            self.selection = None;
            self.value.drain(start..end);
            self.cursor = start;
            return;
        }
        self.selection = None;
        let pos = snap_char_boundary(&self.value, self.cursor);
        if pos > 0 {
            let prev = self.value[..pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
            self.value.drain(prev..pos);
            self.cursor = prev;
        }
    }

    /// Deletes the active selection or the single UTF-8 scalar value after the cursor.
    pub fn delete(&mut self) {
        if self.ime_composition.is_some() {
            return;
        }
        if let Some((start, end)) = self.normalized_selection() {
            self.selection = None;
            self.value.drain(start..end);
            self.cursor = start;
            return;
        }
        self.selection = None;
        let pos = snap_char_boundary(&self.value, self.cursor);
        if pos < self.value.len() {
            let next = pos
                + self.value[pos..]
                    .chars()
                    .next()
                    .map(char::len_utf8)
                    .unwrap_or(0);
            self.value.drain(pos..next);
            self.cursor = pos;
        }
    }

    /// Moves the cursor one UTF-8 scalar value left (or to the start of the active selection).
    pub fn move_left(&mut self) {
        if let Some((start, _)) = self.normalized_selection() {
            self.selection = None;
            self.cursor = start;
            return;
        }
        self.selection = None;
        let pos = snap_char_boundary(&self.value, self.cursor);
        self.cursor = if pos > 0 {
            self.value[..pos]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0)
        } else {
            0
        };
    }

    /// Moves the cursor one UTF-8 scalar value right (or to the end of the active selection).
    pub fn move_right(&mut self) {
        if let Some((_, end)) = self.normalized_selection() {
            self.selection = None;
            self.cursor = end;
            return;
        }
        self.selection = None;
        let pos = snap_char_boundary(&self.value, self.cursor);
        self.cursor = if pos < self.value.len() {
            pos + self.value[pos..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(0)
        } else {
            self.value.len()
        };
    }

    /// Moves the cursor to the beginning of `value` and clears any selection.
    pub fn move_home(&mut self) {
        self.selection = None;
        self.cursor = 0;
    }

    /// Moves the cursor to the end of `value` and clears any selection.
    pub fn move_end(&mut self) {
        self.selection = None;
        self.cursor = self.value.len();
    }

    /// Selects the entire `value` string.
    pub fn select_all(&mut self) {
        self.cursor = self.value.len();
        self.selection = if self.value.is_empty() {
            None
        } else {
            Some((0, self.value.len()))
        };
    }

    /// Pastes single-line text (sanitizing control characters) at the cursor or over the active selection.
    pub fn paste(&mut self, text: &str) {
        self.ime_composition = None;
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        self.replace_selection_with(&clean);
    }

    /// Returns the full rendered string plus an optional byte range `(start, end)` of active IME
    /// composition to underline.
    pub fn display_text_with_ime(&self) -> (String, Option<(usize, usize)>) {
        match self.ime_composition.as_deref() {
            Some(comp) if !comp.is_empty() => {
                let mut out = self.value.clone();
                let insert_at = if let Some((start, end)) = self.normalized_selection() {
                    out.replace_range(start..end, comp);
                    start
                } else {
                    let pos = snap_char_boundary(&out, self.cursor);
                    out.insert_str(pos, comp);
                    pos
                };
                let range = (insert_at, insert_at + comp.len());
                (out, Some(range))
            }
            _ => (self.value.clone(), None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_composition_and_commit_handles_vietnamese_telex() {
        let mut ti = TextInputState {
            focused: true,
            ..Default::default()
        };
        ti.set_ime_composition("baos".into());
        assert_eq!(ti.ime_composition.as_deref(), Some("baos"));

        let (preview, underline) = ti.display_text_with_ime();
        assert_eq!(preview, "baos");
        assert_eq!(underline, Some((0, 4)));

        ti.commit_ime_result("báo".into());
        assert_eq!(ti.value, "báo");
        assert!(ti.ime_composition.is_none());
        assert_eq!(ti.cursor, "báo".len());

        // Backspace deletes ASCII 'o', then multibyte UTF-8 'á' cleanly.
        ti.backspace();
        assert_eq!(ti.value, "bá");
        ti.backspace();
        assert_eq!(ti.value, "b");

        // Select all + paste replaces whole content and sanitizes newlines.
        ti.commit_ime_result("ảng tiếng Việt".into());
        assert_eq!(ti.value, "bảng tiếng Việt");
        ti.select_all();
        ti.paste("Zalo\r\n");
        assert_eq!(ti.value, "Zalo");
        assert_eq!(ti.cursor, 4);
        assert!(ti.selection.is_none());
    }

    #[test]
    fn utf8_navigation_delete_and_mid_composition_preview() {
        let mut ti = TextInputState::default();
        ti.paste("tiếng");
        assert_eq!(ti.cursor, "tiếng".len());

        ti.move_left();
        ti.move_left();
        // Cursor now sits right after "tiế" (before "ng").
        ti.set_ime_composition("nh".into());
        let (rendered, range) = ti.display_text_with_ime();
        assert_eq!(rendered, "tiếnhng");
        let (start, end) = range.expect("expected active IME range");
        assert_eq!(&rendered[start..end], "nh");

        ti.clear_ime_composition();
        assert_eq!(ti.display_text_with_ime(), ("tiếng".to_string(), None));

        ti.delete();
        assert_eq!(ti.value, "tiếg");

        ti.move_home();
        assert_eq!(ti.cursor, 0);
        ti.insert_char('C');
        assert_eq!(ti.value, "Ctiếg");

        ti.move_end();
        assert_eq!(ti.cursor, "Ctiếg".len());

        // Even if cursor is corrupted onto a non-char boundary, operations never panic.
        ti.cursor = "Cti".len() + 1;
        ti.backspace();
        assert!(ti.value.is_char_boundary(ti.cursor));
    }
}
