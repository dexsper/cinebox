//! Refuses source text nested so deeply that a recursive parser would run out of stack and take the app down.
//!
//! The text is only skimmed: strings, comments and regular expressions are skipped by the usual heuristics.

use std::iter::Peekable;
use std::str::Bytes;

use super::{CompileError, SourceFile};

const MAX_OPEN_BRACKETS: usize = 500;
const MAX_RUN_BYTES: usize = 32 * 1_024;

struct Bracket {
    /// Opened by the `${` of a template literal, whose text goes on after the bracket closes.
    is_template: bool,

    outer_run: usize,
}

struct Skimmer<'text> {
    bytes: Peekable<Bytes<'text>>,

    open: Vec<Bracket>,

    /// Bytes of code since the last separator or open bracket. Strings count as one, spaces and comments as none.
    run: usize,

    previous: u8,
}

impl<'text> Skimmer<'text> {
    fn new(text: &'text str) -> Self {
        Self { bytes: text.bytes().peekable(), open: Vec::new(), run: 0, previous: b';' }
    }

    fn next_code_byte(&mut self) -> Option<u8> {
        loop {
            let byte = self.bytes.next()?;

            match (byte, self.bytes.peek()) {
                (b' ' | b'\t' | b'\r' | b'\n', _) => {}
                (b'/', Some(b'/')) => self.skip_line_comment(),
                (b'/', Some(b'*')) => self.skip_block_comment(),
                _ => return Some(byte),
            }
        }
    }

    fn read(&mut self, byte: u8) {
        match byte {
            b'"' | b'\'' => self.skip_quoted(byte),
            b'`' => self.read_template_text(),
            b'/' if self.can_start_regex() => self.skip_regex(),
            b'(' | b'[' | b'{' => self.push_bracket(Bracket { is_template: false, outer_run: self.run }),
            b')' | b']' | b'}' => self.close_bracket(byte),
            b';' | b',' => self.run = 0,
            _ => {}
        }

        self.run += 1;
        self.previous = byte;
    }

    fn push_bracket(&mut self, bracket: Bracket) {
        self.open.push(bracket);
        self.run = 0;
    }

    fn close_bracket(&mut self, byte: u8) {
        let closed = self.open.pop();
        self.run = closed.as_ref().map_or(0, |bracket| bracket.outer_run);

        if closed.is_some_and(|bracket| bracket.is_template) {
            self.read_template_text();
        }

        if byte == b'}' && self.is_before_statement() {
            self.run = 0;
        }
    }

    fn read_template_text(&mut self) {
        while let Some(byte) = self.bytes.next() {
            match byte {
                b'\\' => drop(self.bytes.next()),
                b'`' => return,
                b'$' if self.bytes.next_if_eq(&b'{').is_some() => {
                    self.push_bracket(Bracket { is_template: true, outer_run: self.run });
                    return;
                }
                _ => {}
            }
        }
    }

    fn is_before_statement(&self) -> bool {
        let mut rest = self.bytes.clone().skip_while(u8::is_ascii_whitespace);

        let Some(first) = rest.next() else { return true };

        // After a `}`, `else` begins something new, while `.x`, `: b` and `in c` go on.
        let is_operator = first == b'i' && rest.next() == Some(b'n');

        first.is_ascii_alphabetic() && !is_operator
    }

    fn can_start_regex(&self) -> bool {
        // After a value the slash divides.
        let is_name_end = self.previous.is_ascii_alphanumeric() || matches!(self.previous, b'_' | b'$');
        let is_value_end = matches!(self.previous, b')' | b']' | b'}' | b'"' | b'\'' | b'`');

        self.previous.is_ascii() && !is_name_end && !is_value_end
    }

    fn skip_line_comment(&mut self) {
        self.bytes.find(|byte| *byte == b'\n');
    }

    fn skip_block_comment(&mut self) {
        // The star that opens the comment does not close it in `/*/`.
        self.bytes.next();

        while let Some(byte) = self.bytes.next() {
            if byte == b'*' && self.bytes.next_if_eq(&b'/').is_some() {
                return;
            }
        }
    }

    fn skip_quoted(&mut self, quote: u8) {
        while let Some(byte) = self.bytes.next() {
            match byte {
                b'\\' => drop(self.bytes.next()),
                b'\n' => return,
                _ if byte == quote => return,
                _ => {}
            }
        }
    }

    fn skip_regex(&mut self) {
        let mut is_in_class = false;

        while let Some(byte) = self.bytes.next() {
            match byte {
                b'\\' => drop(self.bytes.next()),
                b'[' => is_in_class = true,
                b']' => is_in_class = false,
                b'/' if !is_in_class => return,
                b'\n' => return,
                _ => {}
            }
        }
    }
}

fn is_too_deep(text: &str) -> bool {
    let mut skimmer = Skimmer::new(text);

    while let Some(byte) = skimmer.next_code_byte() {
        skimmer.read(byte);

        // Brackets are not the only way to nest: every operator of a run may go one level deeper, as in
        // `a => a => ...` or `a ? b : a ? b : ...`. The cheapest construct takes two bytes a level, and the compiler's
        // stack holds 25,000 levels of it. Hand-written and minified code stays below a hundred brackets.
        if skimmer.open.len() > MAX_OPEN_BRACKETS || skimmer.run > MAX_RUN_BYTES {
            return true;
        }
    }

    false
}

/// Fails only with [`CompileError::TooDeep`].
pub(super) fn check(file: SourceFile<'_>) -> Result<(), CompileError> {
    if is_too_deep(file.text) {
        return Err(CompileError::TooDeep { file: file.path.to_owned() });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nested(open: &str, inner: &str, close: &str) -> String {
        [&open.repeat(MAX_RUN_BYTES), inner, &close.repeat(MAX_RUN_BYTES)].concat()
    }

    #[test]
    fn deep_brackets_are_refused() {
        for (open, close) in [("(", ")"), ("[", "]"), ("{a:", "}"), ("f(", ")"), ("()=>{", "}"), ("`${", "}`")] {
            assert!(is_too_deep(&nested(open, "1", close)), "{open}");
        }
    }

    #[test]
    fn long_chains_without_brackets_are_refused() {
        for link in ["!", "a=>", "a?b:", "a?{}:", "if(1)", "for(;;)", ".b", ".b()", ".b({})", "A<", "x:", "{} in"] {
            assert!(is_too_deep(&nested(link, "1", "")), "{link}");
        }
    }

    #[test]
    fn long_flat_code_passes() {
        let statements = "const a = { b: [1, 2], c: `x${f(1)}y` };\nif (a) { b() } else { c() }\n";
        let without_semicolons = "function f() {\n  return a.b(c)\n}\n";
        let regexes = "x.replace(/[(\\[{`'\"]/g, '(').split(/\\(/);\n";
        let strings = "const s = '((((((((((' + \"[[[[[\" // {{{{{\n/* ((((( */;\n";

        for code in [statements, without_semicolons, regexes, strings] {
            assert!(!is_too_deep(&code.repeat(2_000)), "{code}");
        }
    }
}
