//! Comments, which are emails:
//!
//! ```text
//! PER MY LAST EMAIL this loop prints stars KIND REGARDS, ANHAD (4 WORDS)
//! RE: PER MY LAST EMAIL no it does not KIND REGARDS, STEVE (4 WORDS)
//! RE: RE: PER MY LAST EMAIL it does now KIND REGARDS, ANHAD (3 WORDS)
//! ```
//!
//! - All the comments in a program are one thread. Each needs one more `RE:`
//!   than the one before, so adding a comment means editing every later one.
//! - Each must say how many words it has, and be right.
//! - Nobody may sign two in a row. Someone else has to approve.
//! - Running one replaces the current cell with its text, and takes a
//!   millisecond per word. This also makes comments the only string literals.
//! - If STEVE signed the last one to run, he still has the spreadsheet open, and
//!   nobody can change it.

const OPENING: &str = "PER MY LAST EMAIL";
const CLOSING: &str = "KIND REGARDS,";

/// A comment that has passed review.
#[derive(Debug, PartialEq, Eq)]
pub struct Email {
    pub(super) text: String,
    pub(super) words: u32,
    pub(super) signed_by: String,
}

/// The emails read so far.
#[derive(Default)]
pub(super) struct Thread {
    length: usize,
    pub(super) last_signed_by: Option<String>,
}

impl Thread {
    /// Reads the email that `source` starts with, returning it and how many
    /// bytes it took up, or a complaint.
    pub fn read(&mut self, source: &[u8]) -> Result<(Email, usize), String> {
        let mut rest = source;
        let mut replies = 0;
        while let Some(after) = rest.strip_prefix(b"RE:") {
            replies += 1;
            rest = after.trim_ascii_start();
        }
        let Some(rest) = rest.strip_prefix(OPENING.as_bytes()) else {
            return Err(format!(
                "unexpected text: in production, comments start with `{OPENING}`"
            ));
        };
        if replies != self.length {
            return Err(format!(
                "this is email number {} in the thread, so it needs exactly {} `RE:`, not {replies}",
                self.length + 1,
                self.length,
            ));
        }

        let (text, rest) = split_once(rest, CLOSING)
            .ok_or_else(|| format!("this email never ends with `{CLOSING}`"))?;
        let (signature, rest) = split_once(rest, ")")
            .filter(|(signature, _)| !signature.contains(&b'\n'))
            .ok_or_else(unsigned)?;
        let signature = String::from_utf8_lossy(signature);
        let (name, claim) = signature.split_once('(').ok_or_else(unsigned)?;
        let name = name.trim();
        if name.is_empty() {
            return Err(unsigned());
        }

        let text = String::from_utf8_lossy(text).trim().to_string();
        let words = text.split_whitespace().count();
        let count = match words {
            1 => "1 WORD".to_string(),
            _ => format!("{words} WORDS"),
        };
        if claim != count {
            return Err(format!(
                "this email claims to have ({claim}), but it has ({count})"
            ));
        }

        if self.last_signed_by.as_deref() == Some(name) {
            return Err(format!(
                "{name} also signed the previous email: someone else has to approve this one"
            ));
        }
        self.last_signed_by = Some(name.to_string());
        self.length += 1;

        let email = Email {
            text,
            words: u32::try_from(words).unwrap_or(u32::MAX),
            signed_by: name.to_string(),
        };
        Ok((email, source.len() - rest.len()))
    }
}

fn unsigned() -> String {
    format!("this email needs a signature, such as `{CLOSING} ANHAD (3 WORDS)`")
}

/// `str::split_once`, for bytes.
fn split_once<'a>(source: &'a [u8], separator: &str) -> Option<(&'a [u8], &'a [u8])> {
    let start = source
        .windows(separator.len())
        .position(|window| window == separator.as_bytes())?;
    Some((&source[..start], &source[start + separator.len()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads a whole thread, stopping at the first complaint.
    fn read_all(source: &str) -> Result<Vec<String>, String> {
        let mut thread = Thread::default();
        let mut rest = source.trim_start();
        let mut texts = Vec::new();
        while !rest.is_empty() {
            let (email, length) = thread.read(rest.as_bytes())?;
            texts.push(email.text);
            rest = rest[length..].trim_start();
        }
        Ok(texts)
    }

    #[track_caller]
    fn assert_complaint(source: &str, expected: &str) {
        let complaint = read_all(source).unwrap_err();
        assert!(complaint.contains(expected), "{complaint}");
    }

    #[test]
    fn reads_a_thread() {
        let source = "
            PER MY LAST EMAIL this prints\n stars KIND REGARDS, ANHAD (3 WORDS)
            RE: PER MY LAST EMAIL no KIND REGARDS, STEVE (1 WORD)
            RE: RE: PER MY LAST EMAIL KIND REGARDS, ANHAD (0 WORDS)";
        assert_eq!(read_all(source).unwrap(), ["this prints\n stars", "no", ""]);
    }

    #[test]
    fn replies_must_be_counted() {
        assert_complaint(
            "RE: PER MY LAST EMAIL a KIND REGARDS, A (1 WORD)",
            "number 1 in the thread, so it needs exactly 0 `RE:`, not 1",
        );
        assert_complaint(
            "PER MY LAST EMAIL a KIND REGARDS, A (1 WORD)
             PER MY LAST EMAIL b KIND REGARDS, B (1 WORD)",
            "number 2 in the thread, so it needs exactly 1 `RE:`, not 0",
        );
    }

    #[test]
    fn words_must_be_counted() {
        assert_complaint(
            "PER MY LAST EMAIL a b KIND REGARDS, A (3 WORDS)",
            "claims to have (3 WORDS), but it has (2 WORDS)",
        );
        assert_complaint(
            "PER MY LAST EMAIL a KIND REGARDS, A (1 WORDS)",
            "but it has (1 WORD)",
        );
    }

    #[test]
    fn nobody_approves_their_own_email() {
        assert_complaint(
            "PER MY LAST EMAIL a KIND REGARDS, A (1 WORD)
             RE: PER MY LAST EMAIL b KIND REGARDS, A (1 WORD)",
            "someone else has to approve",
        );
    }

    #[test]
    fn emails_must_be_signed() {
        assert_complaint("PER MY LAST EMAIL a", "never ends");
        for signature in ["", " A", " (1 WORD)", " A\n(1 WORD)"] {
            assert_complaint(
                &format!("PER MY LAST EMAIL a KIND REGARDS,{signature}"),
                "needs a signature",
            );
        }
    }
}
