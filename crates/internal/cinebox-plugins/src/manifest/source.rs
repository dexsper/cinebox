//! What the text of `index` tells before anything runs: the id, the api version, and where each field is written.

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    CallExpression, Declaration, Expression, ObjectPropertyKind, Program, Statement, VariableDeclaration,
};
use oxc_ast_visit::{Visit, walk};
use oxc_span::GetSpan;

use super::{API_VERSION, ManifestError, PluginId, Problem, ProblemKind};
use crate::compile::{Location, SourceFile};

struct Head<'program, 'ast> {
    file: SourceFile<'program>,
    program: &'program Program<'ast>,
    definition: &'program Expression<'ast>,
}

struct DefinitionSearch<'program, 'ast, F, R> {
    program: &'program Program<'ast>,

    /// Taken by the first call that is found.
    read: Option<F>,

    answer: Option<R>,
}

struct Child<'program, 'ast> {
    offset: u32,

    /// `None` for an element that is no expression, such as a spread.
    value: Option<&'program Expression<'ast>>,
}

impl<'program, 'ast> Head<'program, 'ast> {
    fn read(&self) -> Result<PluginId, ManifestError> {
        let api = self.api()?;

        if api > API_VERSION {
            return Err(ManifestError::NewerApi(api));
        }

        self.id()
    }

    fn api(&self) -> Result<u32, ManifestError> {
        let value = self.value("api")?;

        let Expression::NumericLiteral(number) = value else { return Err(self.not_literal("api", value)) };

        whole_number(number.value).ok_or_else(|| self.wrong("api", value, "a whole number"))
    }

    fn id(&self) -> Result<PluginId, ManifestError> {
        let value = self.value("id")?;

        let Expression::StringLiteral(text) = value else { return Err(self.not_literal("id", value)) };

        PluginId::parse(&text.value).ok_or_else(|| self.wrong("id", value, "an id such as com.example.tv"))
    }

    fn value(&self, field: &str) -> Result<&'program Expression<'ast>, ManifestError> {
        let written = child(self.definition, field).and_then(|found| found.value);
        let value = written.map(|value| resolve(self.program, value));

        value.ok_or_else(|| self.problem(field, self.definition, ProblemKind::Missing))
    }

    fn not_literal(&self, field: &'static str, value: &Expression<'ast>) -> ManifestError {
        ManifestError::NotLiteral { at: self.location(value), field }
    }

    fn wrong(&self, field: &str, value: &Expression<'ast>, expected: &str) -> ManifestError {
        self.problem(field, value, ProblemKind::wrong(expected))
    }

    fn problem(&self, field: &str, place: &Expression<'ast>, kind: ProblemKind) -> ManifestError {
        let at = Some(self.location(place));

        ManifestError::Problems(vec![Problem { path: vec![field.to_owned()], kind, at }])
    }

    fn location(&self, place: &Expression<'ast>) -> Location {
        self.file.location(place.span().start)
    }
}

impl<'ast, F: FnOnce(&Expression<'ast>) -> R, R> Visit<'ast> for DefinitionSearch<'_, 'ast, F, R> {
    fn visit_call_expression(&mut self, call: &CallExpression<'ast>) {
        let Some(definition) = definition_in(self.program, call) else {
            walk::walk_call_expression(self, call);
            return;
        };

        if let Some(read) = self.read.take() {
            self.answer = Some(read(definition));
        }
    }
}

fn whole_number(value: f64) -> Option<u32> {
    let is_whole = value.fract() == 0.0 && (1.0..=f64::from(u32::MAX)).contains(&value);

    // A whole double prints without a fraction, so the text is a valid integer.
    if is_whole { value.to_string().parse().ok() } else { None }
}

fn variables<'program, 'ast>(statement: &'program Statement<'ast>) -> Option<&'program VariableDeclaration<'ast>> {
    if let Statement::VariableDeclaration(variables) = statement {
        return Some(variables);
    }

    let Statement::ExportDeclaration(export) = statement else { return None };

    let Declaration::VariableDeclaration(variables) = &export.declaration else { return None };

    Some(variables)
}

fn constant<'program, 'ast>(program: &'program Program<'ast>, name: &str) -> Option<&'program Expression<'ast>> {
    let mut declarators = program.body.iter().filter_map(variables).flat_map(|variables| &variables.declarations);
    let found = declarators.find(|declarator| declarator.id.get_identifier_name().is_some_and(|id| id == name))?;

    found.init.as_ref().map(Expression::get_inner_expression)
}

fn resolve<'program, 'ast>(
    program: &'program Program<'ast>,
    value: &'program Expression<'ast>,
) -> &'program Expression<'ast> {
    let inner = value.get_inner_expression();

    let Expression::Identifier(name) = inner else { return inner };

    constant(program, &name.name).unwrap_or(inner)
}

fn definition_in<'program, 'ast>(
    program: &'program Program<'ast>,
    call: &'program CallExpression<'ast>,
) -> Option<&'program Expression<'ast>> {
    if !call.callee.is_specific_id("definePlugin") {
        return None;
    }

    let definition = resolve(program, call.arguments.first()?.as_expression()?);

    matches!(definition, Expression::ObjectExpression(_)).then_some(definition)
}

fn with_definition<'ast, R>(program: &Program<'ast>, read: impl FnOnce(&Expression<'ast>) -> R) -> Option<R> {
    // A visitor sees each call only while it is visited, so the definition is read there and not given back.
    let mut search = DefinitionSearch { program, read: Some(read), answer: None };
    search.visit_program(program);

    search.answer
}

/// Read `id` and `api` without running the plugin. A plugin for a newer api may fail on its first import, so this is
/// what makes "update Cinebox" possible to say.
///
/// Must run on the compiler's thread, on a text that `compile` accepted.
///
/// # Errors
///
/// [`ManifestError::NewerApi`] before anything else is looked at; otherwise what is missing or computed.
pub(crate) fn read_head(file: SourceFile<'_>) -> Result<PluginId, ManifestError> {
    let allocator = Allocator::default();
    let program = file.parse(&allocator).program;
    let id = with_definition(&program, |definition| Head { file, program: &program, definition }.read());

    id.unwrap_or_else(|| Err(ManifestError::NoDefinition { file: file.path.to_owned() }))
}

fn child<'program, 'ast>(container: &'program Expression<'ast>, name: &str) -> Option<Child<'program, 'ast>> {
    if let Expression::ArrayExpression(array) = container {
        let element = array.elements.get(name.parse::<usize>().ok()?)?;

        return Some(Child { offset: element.span().start, value: element.as_expression() });
    }

    let Expression::ObjectExpression(object) = container else { return None };

    // The last one wins, as it does when the code runs.
    object.properties.iter().rev().find_map(|kind| {
        let ObjectPropertyKind::ObjectProperty(property) = kind else { return None };

        let is_named = property.key.static_name().is_some_and(|key| key == name);

        is_named.then(|| Child { offset: property.span.start, value: Some(&property.value) })
    })
}

fn offset_of(program: &Program<'_>, definition: &Expression<'_>, path: &[String]) -> Option<u32> {
    let Some((field, parents)) = path.split_last() else { return Some(definition.span().start) };

    let mut container = definition;

    for name in parents {
        container = resolve(program, child(container, name)?.value?);
    }

    // A field that is not there is missing from its object, so the object is the place to look at.
    Some(child(container, field).map_or(container.span().start, |found| found.offset))
}

/// Fill in where each problem is written. Fields that are computed or live in another file keep no place.
///
/// Must run on the compiler's thread, on a text that `compile` accepted.
pub(crate) fn locate(file: SourceFile<'_>, problems: &mut [Problem]) {
    let allocator = Allocator::default();
    let program = file.parse(&allocator).program;

    with_definition(&program, |definition| {
        for problem in problems {
            let offset = offset_of(&program, definition, &problem.path);
            problem.at = offset.map(|offset| file.location(offset));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Result<PluginId, ManifestError> {
        read_head(SourceFile { path: "index.ts", text })
    }

    fn message(text: &str) -> String {
        head(text).unwrap_err().to_string()
    }

    fn missing(path: &[&str]) -> Problem {
        let path = path.iter().map(|name| (*name).to_owned()).collect();

        Problem { path, kind: ProblemKind::Missing, at: None }
    }

    #[test]
    fn id_and_api_are_found_however_the_plugin_is_exported() {
        for text in [
            "export default definePlugin({ id: 'com.example.tv', api: 1 });",
            "const p = definePlugin<Options>({ 'id': 'com.example.tv', api: 1 } satisfies Plugin);\nexport default p;",
            "const id = 'com.example.tv';\nconst plugin = { id, api: 1 };\nexport default definePlugin(plugin);",
            "export const id = 'com.example.tv';\nexport default definePlugin({ id: id, api: (1) });",
        ] {
            assert_eq!(head(text).unwrap().as_str(), "com.example.tv", "{text}");
        }
    }

    #[test]
    fn a_newer_api_is_told_whatever_else_is_wrong() {
        let text = "import { brandNew } from 'cinebox';\nexport default definePlugin({ api: 2, id: brandNew() });";

        assert_eq!(head(text), Err(ManifestError::NewerApi(2)));
    }

    #[test]
    fn a_computed_or_missing_head_points_at_its_place() {
        let computed_id = "definePlugin({\n  api: 1,\n  id: make(),\n});";

        assert_eq!(message("export default {};"), "index.ts must call definePlugin with an object");
        assert!(message("definePlugin({\n  id: 'a.b'\n});").ends_with("index.ts:1:14: `api` is missing"));
        assert_eq!(message(computed_id), "index.ts:3:7: `id` must be written as a plain value");
        assert!(message("definePlugin({ api: 1, id: 'TV' });").contains("index.ts:1:28: `id` must be an id"));
    }

    #[test]
    fn problems_are_found_through_constants_and_lists() {
        let text = "const hd = {\n  titel: 'HD',\n};\ndefinePlugin({\n  hosts: ['a.com',\n    'b c'],\n  \
                    extensions: { sources: { hd } },\n});";
        let mut problems = [
            missing(&["extensions", "sources", "hd", "titel"]),
            missing(&["extensions", "sources", "hd", "title"]),
            missing(&["hosts", "1"]),
            missing(&["settings", "a", "type"]),
        ];

        locate(SourceFile { path: "index.ts", text }, &mut problems);

        let place = |problem: &Problem| problem.at.as_ref().map(|at| (at.line, at.column));
        let places: Vec<_> = problems.iter().map(place).collect();

        assert_eq!(places, [Some((2, 3)), Some((1, 12)), Some((6, 5)), None]);
    }
}
