//! TypeScript to JavaScript: types are dropped, nothing newer is rewritten, and a source map is kept.

mod nesting;
pub(crate) mod trace;

use std::fmt;
use std::path::{Path, PathBuf};
use std::thread;

use oxc_allocator::Allocator;
use oxc_ast::ast::{Expression, ImportExpression, Program, Statement};
use oxc_ast_visit::{Visit, walk};
use oxc_codegen::{Codegen, CodegenOptions, CommentOptions};
use oxc_diagnostics::Diagnostics;
use oxc_parser::{Parser, ParserReturn};
use oxc_semantic::SemanticBuilder;
use oxc_span::{LabeledSpan, SourceType};
use oxc_transformer::{TransformOptions, Transformer};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::MEBIBYTE;

const COMPILER_STACK_BYTES: usize = 64 * MEBIBYTE;

/// A place in the plugin's own source. Lines and columns start at 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

/// Why a source file cannot be turned into JavaScript.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CompileError {
    #[error("{at}: {message}")]
    Syntax { at: Location, message: String },

    #[error("{file} is nested too deeply")]
    TooDeep { file: String },

    #[error("the plugin compiler stopped unexpectedly")]
    Interrupted,
}

/// A file as the author wrote it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SourceFile<'text> {
    /// Relative to the plugin's folder. `.ts` is TypeScript, anything else is JavaScript.
    pub(crate) path: &'text str,

    pub(crate) text: &'text str,
}

/// One compiled source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Module {
    pub(crate) code: String,

    /// Source map, version 3, as JSON.
    pub(crate) map: String,

    /// Specifiers this file imports once the types are gone, as written.
    #[serde(skip)]
    pub(crate) imports: Vec<String>,
}

#[derive(Debug, Default)]
struct Imports(Vec<String>);

impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}:{}", self.file, self.line, self.column)
    }
}

impl<'text> SourceFile<'text> {
    /// Must run on the thread of [`on_deep_stack`], on a text that `nesting` let through.
    pub(crate) fn parse(self, allocator: &'text Allocator) -> ParserReturn<'text> {
        let is_typescript = Path::new(self.path).extension().is_some_and(|extension| extension == "ts");
        let source_type = if is_typescript { SourceType::ts() } else { SourceType::mjs() };

        Parser::new(allocator, self.text, source_type).parse()
    }

    /// `offset` is in bytes. Past the end counts as the end, and inside a character gives the column after it.
    pub(crate) fn location(self, offset: u32) -> Location {
        let end = self.text.len().min(offset as usize);
        let mut lines = self.text.as_bytes()[..end].rsplit(|byte| *byte == b'\n');
        let current_line = lines.next().unwrap_or_default();
        let is_char_start = |byte: &&u8| (**byte & 0b1100_0000) != 0b1000_0000;
        let column = current_line.iter().filter(is_char_start).count();

        Location { file: self.path.to_owned(), line: one_based(lines.count()), column: one_based(column) }
    }

    fn reject_errors(self, diagnostics: &Diagnostics) -> Result<(), CompileError> {
        let Some(error) = diagnostics.errors().next() else { return Ok(()) };

        let offset = error.labels.first().map_or(0, LabeledSpan::offset);

        Err(CompileError::Syntax { at: self.location(offset), message: error.message.clone().into_owned() })
    }
}

impl<'ast> Visit<'ast> for Imports {
    fn visit_statement(&mut self, statement: &Statement<'ast>) {
        let source = statement.as_module_declaration().and_then(|declaration| declaration.source());
        self.0.extend(source.map(|specifier| specifier.value.to_string()));

        walk::walk_statement(self, statement);
    }

    fn visit_import_expression(&mut self, import: &ImportExpression<'ast>) {
        if let Expression::StringLiteral(specifier) = &import.source {
            self.0.push(specifier.value.to_string());
        }

        walk::walk_import_expression(self, import);
    }
}

fn one_based(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX).saturating_add(1)
}

fn generate(path: &str, program: &Program<'_>) -> Module {
    let options = CodegenOptions {
        comments: CommentOptions::disabled(),
        source_map_path: Some(PathBuf::from(path)),
        ..CodegenOptions::default()
    };

    let printed = Codegen::new().with_options(options).build(program);
    let map = printed.map.map(|map| map.to_json_string()).unwrap_or_default();

    let mut imports = Imports::default();
    imports.visit_program(program);

    Module { code: printed.code, map, imports: imports.0 }
}

/// Must run on the thread of [`on_deep_stack`].
///
/// # Errors
///
/// The first syntax error, or a file nested deeper than the compiler's stack allows.
pub(crate) fn compile(file: SourceFile<'_>) -> Result<Module, CompileError> {
    nesting::check(file)?;

    let allocator = Allocator::default();
    let parsed = file.parse(&allocator);
    file.reject_errors(&parsed.diagnostics)?;

    let mut program = parsed.program;
    let analyzed = SemanticBuilder::new().with_check_syntax_error(true).with_enum_eval(true).build(&program);
    file.reject_errors(&analyzed.diagnostics)?;

    let options = TransformOptions::default();
    let transformer = Transformer::new(&allocator, Path::new(file.path), &options);
    let outcome = transformer.build_with_scoping(analyzed.semantic.into_scoping(), &mut program);
    file.reject_errors(&outcome.diagnostics)?;

    Ok(generate(file.path, &program))
}

/// Run `job` on a thread with a stack deep enough for the compiler, without blocking the async runtime.
///
/// # Errors
///
/// [`CompileError::Interrupted`] when the thread cannot start or `job` panics.
pub(crate) async fn on_deep_stack<T, F>(job: F) -> Result<T, CompileError>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (reply, answer) = oneshot::channel();

    // oxc walks the tree recursively. `nesting` lets nothing through that needs a deeper stack than this.
    let builder = thread::Builder::new().name("plugin-compiler".to_owned()).stack_size(COMPILER_STACK_BYTES);
    let spawned = builder.spawn(move || {
        if reply.send(job()).is_err() {
            tracing::debug!("plugin compiler answer dropped, the caller went away");
        }
    });

    if let Err(error) = spawned {
        tracing::warn!(%error, "cannot start the plugin compiler");
        return Err(CompileError::Interrupted);
    }

    // The channel closes without an answer only when `job` panicked.
    answer.await.map_err(|_| CompileError::Interrupted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_go_away_and_enums_stay() {
        let text = "import type { A } from './types';\nimport { b, type C } from './b.js';\nenum E { One = 1 }\n\
                    export const x: C = b(E.One as number)!;";

        let module = compile(SourceFile { path: "index.ts", text }).unwrap();

        assert!(!module.code.contains("types") && !module.code.contains(": C"), "{}", module.code);
        assert!(module.code.contains("One"), "{}", module.code);
        assert_eq!(module.imports, ["./b.js"]);
    }

    #[test]
    fn every_kind_of_import_is_listed() {
        let text = "import a from './a';\nexport { b } from './b';\nexport * from './c';\n\
                    const d = () => import('./d');\nimport('./e' + a);";

        let module = compile(SourceFile { path: "index.js", text }).unwrap();

        assert_eq!(module.imports, ["./a", "./b", "./c", "./d"]);
    }

    #[test]
    fn a_syntax_error_points_at_its_place() {
        let file = SourceFile { path: "lib/a.ts", text: "const a = 1;\nconst т = ;\n" };

        let error = compile(file).unwrap_err().to_string();

        assert!(error.starts_with("lib/a.ts:2:11: "), "{error}");
    }

    #[test]
    fn a_name_declared_twice_is_an_error() {
        let error = compile(SourceFile { path: "index.ts", text: "let a = 1;\nlet a = 2;" }).unwrap_err();

        assert!(matches!(error, CompileError::Syntax { .. }));
    }

    #[test]
    fn javascript_files_have_no_types() {
        assert!(compile(SourceFile { path: "index.js", text: "const a: number = 1;" }).is_err());
    }
}
