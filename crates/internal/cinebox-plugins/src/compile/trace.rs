//! Turns places in compiled code back into places in the author's files.

use oxc_sourcemap::SourceMap;

use super::Location;

struct Frame<'line> {
    before: &'line str,
    at: Location,
    after: &'line str,
}

impl<'line> Frame<'line> {
    fn parse(line: &'line str) -> Option<Self> {
        // `    at load (lib/a.ts:12:5)`, or `    at lib/a.ts:12:5` without a function.
        let end = line.rfind(|letter: char| letter.is_ascii_digit())? + 1;
        let (rest, column) = line[..end].rsplit_once(':')?;
        let (rest, line_number) = rest.rsplit_once(':')?;
        let start = rest.rfind(['(', ' ']).map_or(0, |index| index + 1);

        let file = rest[start..].to_owned();
        let at = Location { file, line: line_number.parse().ok()?, column: column.parse().ok()? };

        Some(Self { before: &rest[..start], at, after: &line[end..] })
    }
}

fn original_location(map: &str, compiled: &Location) -> Option<Location> {
    // Without a readable map the stack still tells something, so the line stays as it is.
    let map = SourceMap::from_json_string(map).ok()?;
    let table = map.generate_lookup_table();
    let token = map.lookup_token_approx(&table, compiled.line.checked_sub(1)?, compiled.column.saturating_sub(1))?;

    Some(Location { file: compiled.file.clone(), line: token.get_src_line() + 1, column: token.get_src_col() + 1 })
}

fn restore_line<'map>(line: &str, map_of: &impl Fn(&str) -> Option<&'map str>) -> Option<String> {
    let frame = Frame::parse(line)?;
    let at = original_location(map_of(&frame.at.file)?, &frame.at)?;

    Some(format!("{}{at}{}", frame.before, frame.after))
}

/// Rewrite every `file:line:column` of a stack whose file `map_of` knows.
pub(crate) fn restore<'map>(stack: &str, map_of: impl Fn(&str) -> Option<&'map str>) -> String {
    let restored = stack.lines().map(|line| restore_line(line, &map_of).unwrap_or_else(|| line.to_owned()));
    let lines: Vec<String> = restored.collect();

    lines.join("\n")
}

/// The first place of an already restored stack that belongs to the plugin.
pub(crate) fn first_place(stack: &str, is_plugin_file: impl Fn(&str) -> bool) -> Option<Location> {
    let mut frames = stack.lines().filter_map(Frame::parse);

    frames.find(|frame| is_plugin_file(&frame.at.file)).map(|frame| frame.at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::{SourceFile, compile};

    #[test]
    fn a_stack_shows_the_authors_lines() {
        let text = "interface A {\n  a: string;\n}\n\n// comment\nexport function f(a: A) {\n  throw \
                    new Error(a.a);\n}\n";
        let module = compile(SourceFile { path: "lib/f.ts", text }).unwrap();
        let line = 1 + module.code.lines().position(|line| line.contains("throw")).unwrap();
        let stack = format!("    at f (lib/f.ts:{line}:8)\n    at <anonymous> (native)\n    at other.ts:1:1");

        let restored = restore(&stack, |file| (file == "lib/f.ts").then_some(module.map.as_str()));

        assert_eq!(restored, "    at f (lib/f.ts:7:9)\n    at <anonymous> (native)\n    at other.ts:1:1");
        assert_eq!(first_place(&restored, |file| file == "other.ts").unwrap().to_string(), "other.ts:1:1");
    }
}
