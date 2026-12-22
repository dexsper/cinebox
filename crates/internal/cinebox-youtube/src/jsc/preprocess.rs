//! Port of `preprocessPlayer` from yt-dlp EJS (`src/yt/solver/solvers.ts` and `nsig.ts`, Unlicense) to the oxc AST.
//!
//! The output is the player with its top-level side effects dropped and `_result.n` / `_result.sig` assigned at the
//! end of the player closure. It is cut from the source by spans instead of being regenerated, so a kept statement
//! keeps its exact text.

#![expect(
    clippy::wildcard_enum_match_arm,
    reason = "every matcher here picks a few of the dozens of oxc AST variants, as EJS does, and ignores the rest"
)]

use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, ArrayExpressionElement, ArrowFunctionBody, AssignmentOperator, AssignmentTarget, BinaryOperator,
    CallExpression, Expression, FunctionBody, NewExpression, Program, Statement, UnaryOperator,
};
use oxc_ast_visit::{Visit, walk};
use oxc_parser::{ParseOptions, Parser};
use oxc_span::{GetSpan, SourceType};

use super::JsError;

/// `setup.ts`: browser globals the player reads while it loads.
const SETUP: &str = r#"if (typeof globalThis.XMLHttpRequest === "undefined") {
    globalThis.XMLHttpRequest = { prototype: {} };
}
if (typeof URL === "undefined") {
    globalThis.location = {
        hash: "",
        host: "www.youtube.com",
        hostname: "www.youtube.com",
        href: "https://www.youtube.com/watch?v=yt-dlp-wins",
        origin: "https://www.youtube.com",
        password: "",
        pathname: "/watch",
        port: "",
        protocol: "https:",
        search: "?v=yt-dlp-wins",
        username: "",
    };
} else {
    globalThis.location = new URL("https://www.youtube.com/watch?v=yt-dlp-wins");
}
if (typeof globalThis.document === "undefined") {
    globalThis.document = Object.create(null);
}
if (typeof globalThis.navigator === "undefined") {
    globalThis.navigator = Object.create(null);
}
if (typeof globalThis.self === "undefined") {
    globalThis.self = globalThis;
}
if (typeof globalThis.window === "undefined") {
    globalThis.window = globalThis;
}
globalThis.window.location = globalThis.location;
"#;

/// `multiTry`: every candidate runs, and they must agree on one answer.
const MULTI_TRY_HEAD: &str =
    "(_input) => {\n  const _results = new Set();\n  const errors = [];\n  for (const _generator of [";
const MULTI_TRY_TAIL: &str = r#"]) {
    try {
      _results.add(_generator(_input));
    } catch (e) {
      errors.push(e);
    }
  }
  if (!_results.size) {
    throw `no solutions: ${errors.join(", ")}`;
  }
  if (_results.size !== 1) {
    throw `invalid solutions: ${[..._results].map(x => JSON.stringify(x)).join(", ")}`;
  }
  return _results.values().next().value;
}"#;

/// The body of `createSolver` after the url constructor call.
const SOLVER_TAIL: &str = r#"  url.set("n", n);
  const proto = Object.getPrototypeOf(url);
  const keys = Object.keys(proto).concat(Object.getOwnPropertyNames(proto));
  for (const key of keys) {
    if (!["constructor", "set", "get", "clone"].includes(key)) {
      url[key]();
      break;
    }
  }
  const s = url.get("s");
  return {
    sig: s ? decodeURIComponent(s) : null,
    n: url.get("n") ?? null,
  };
}"#;

/// The string pool sits among the first statements of the player closure.
const POOL_SCAN_STATEMENTS: usize = 30;
/// An array literal shorter than this is not the string pool.
const POOL_MIN_ELEMENTS: usize = 500;
/// `resolveOp` looks for the key fix-up only at the top of the solver body.
const OP_SCAN_STATEMENTS: usize = 5;

/// The solver functions found in the player, as JS source of arrow functions taking `{sig, n}`.
struct Solvers {
    candidates: Vec<String>,
}

/// Indices of `set`, `alr` and `yes` in the string pool, folded as EJS `extractArray` does.
#[derive(Clone, Copy)]
struct Pool {
    set: i32,
    set_alr: i32,
    alr_yes: i32,
}

/// How a candidate solver is referred to: its source text and the name its call sites use.
#[derive(Clone, Copy)]
struct SolverName<'a> {
    text: &'a str,
    callee: Option<&'a str>,
}

#[derive(Clone, Copy)]
struct Position {
    value: f64,
    is_xor: bool,
}

/// What `findXorValue` learned from the pool lookup inside a solver.
#[derive(Clone, Copy)]
enum XorKey {
    Direct,
    Key(i32),
}

/// Preprocess a player script into code that fills `_result.n` and `_result.sig` when run as a function body.
///
/// # Errors
///
/// `JsError::Parse` when oxc gives up on the script, `JsError::Layout` when the player closure is not where EJS
/// expects it.
pub(crate) fn preprocess(player: &str) -> Result<String, JsError> {
    let allocator = Allocator::default();
    let options = ParseOptions { preserve_parens: false, ..ParseOptions::default() };
    let parsed = Parser::new(&allocator, player, SourceType::cjs()).with_options(options).parse();

    if parsed.panicked {
        return Err(JsError::Parse);
    }

    let (body, skip) = player_closure(&parsed.program).ok_or(JsError::Layout)?;
    let statements = body.statements.get(skip..).unwrap_or_default();
    let helpers = prototype_helpers(statements);
    let kept: Vec<&Statement<'_>> = statements.iter().filter(|statement| is_kept(statement, &helpers)).collect();
    let solvers = find_solvers(player, &kept);

    Ok(render(player, body, &kept, &solvers))
}

/// The body of the player closure and how many of its leading statements EJS drops.
fn player_closure<'p, 'a>(program: &'p Program<'a>) -> Option<(&'p FunctionBody<'a>, usize)> {
    match program.body.as_slice() {
        // `(function(){...}).call(this)`
        [Statement::ExpressionStatement(statement)] => {
            let Expression::CallExpression(call) = &statement.expression else { return None };
            let Expression::StaticMemberExpression(member) = &call.callee else { return None };
            let Expression::FunctionExpression(function) = &member.object else { return None };

            Some((function.body.as_deref()?, 0))
        }
        // `var _yt_player={};(function(g){var window=this;...})(_yt_player)`: `var window = this;` goes.
        [_, Statement::ExpressionStatement(statement)] => {
            let Expression::CallExpression(call) = &statement.expression else { return None };
            let Expression::FunctionExpression(function) = &call.callee else { return None };

            Some((function.body.as_deref()?, 1))
        }
        _ => None,
    }
}

/// `findPrototypeHelpers`: functions that install a prototype, whose top-level calls must stay.
fn prototype_helpers<'a>(statements: &[Statement<'a>]) -> Vec<Vec<&'a str>> {
    let mut helpers = Vec::new();

    for statement in statements {
        let Statement::ExpressionStatement(expression) = statement else { continue };
        let Expression::AssignmentExpression(assignment) = &expression.expression else { continue };
        let Expression::FunctionExpression(function) = &assignment.right else { continue };
        let Some(body) = function.body.as_deref() else { continue };

        if !body.statements.iter().any(assigns_prototype) {
            continue;
        }

        let Some(path) = target_path(&assignment.left) else { continue };

        helpers.push(path);
    }

    helpers
}

fn assigns_prototype(statement: &Statement<'_>) -> bool {
    let Statement::ExpressionStatement(expression) = statement else { return false };
    let Expression::AssignmentExpression(assignment) = &expression.expression else { return false };

    match &assignment.left {
        AssignmentTarget::StaticMemberExpression(member) => member.property.name == "prototype",
        AssignmentTarget::ComputedMemberExpression(member) => {
            matches!(&member.expression, Expression::Identifier(name) if name.name == "prototype")
        }
        _ => false,
    }
}

fn target_path<'a>(target: &AssignmentTarget<'a>) -> Option<Vec<&'a str>> {
    match target {
        AssignmentTarget::AssignmentTargetIdentifier(name) => Some(vec![name.name.as_str()]),
        AssignmentTarget::StaticMemberExpression(member) => {
            let mut path = expression_path(&member.object)?;
            path.push(member.property.name.as_str());
            Some(path)
        }
        AssignmentTarget::ComputedMemberExpression(member) => {
            let Expression::Identifier(property) = &member.expression else { return None };
            let mut path = expression_path(&member.object)?;
            path.push(property.name.as_str());
            Some(path)
        }
        _ => None,
    }
}

/// A chain of identifiers such as `a.b.c`, also through `a[b]`, as EJS `matchesStructure` compares them.
fn expression_path<'a>(expression: &Expression<'a>) -> Option<Vec<&'a str>> {
    match expression {
        Expression::Identifier(name) => Some(vec![name.name.as_str()]),
        Expression::StaticMemberExpression(member) => {
            let mut path = expression_path(&member.object)?;
            path.push(member.property.name.as_str());
            Some(path)
        }
        Expression::ComputedMemberExpression(member) => {
            let Expression::Identifier(property) = &member.expression else { return None };
            let mut path = expression_path(&member.object)?;
            path.push(property.name.as_str());
            Some(path)
        }
        _ => None,
    }
}

/// `modifyPlayer`: a top-level expression statement stays only when it assigns, is a literal, or calls a helper.
fn is_kept(statement: &Statement<'_>, helpers: &[Vec<&str>]) -> bool {
    let Statement::ExpressionStatement(statement) = statement else { return true };

    match &statement.expression {
        Expression::CallExpression(call) => expression_path(&call.callee).is_some_and(|path| helpers.contains(&path)),
        Expression::AssignmentExpression(_)
        | Expression::StringLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::RegExpLiteral(_) => true,
        _ => false,
    }
}

/// `getSolutions`: every top-level function that looks like the url signer becomes a candidate.
fn find_solvers(source: &str, statements: &[&Statement<'_>]) -> Solvers {
    let pool = string_pool(statements);
    let candidates = statements.iter().filter_map(|statement| extract(source, statement, pool, statements)).collect();

    Solvers { candidates }
}

/// `extractArray`.
fn string_pool(statements: &[&Statement<'_>]) -> Option<Pool> {
    for statement in statements.iter().take(POOL_SCAN_STATEMENTS) {
        for expression in initializers(statement) {
            let Some(pool) = pool_strings(expression) else { continue };
            let Some(pool) = pool_indices(&pool) else { continue };

            return Some(pool);
        }
    }

    None
}

/// `getExpressions`: the initializers of a declaration or the value of an assignment.
fn initializers<'s, 'a>(statement: &'s Statement<'a>) -> Vec<&'s Expression<'a>> {
    match statement {
        Statement::VariableDeclaration(declaration) => {
            declaration.declarations.iter().filter_map(|declarator| declarator.init.as_ref()).collect()
        }
        Statement::ExpressionStatement(statement) => match &statement.expression {
            Expression::AssignmentExpression(assignment) => vec![&assignment.right],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn pool_strings(expression: &Expression<'_>) -> Option<Vec<String>> {
    match expression {
        Expression::ArrayExpression(array) if array.elements.len() > POOL_MIN_ELEMENTS => {
            Some(array.elements.iter().map(element_string).collect())
        }
        Expression::CallExpression(call) => split_pool(call),
        _ => None,
    }
}

fn element_string(element: &ArrayExpressionElement<'_>) -> String {
    match element {
        ArrayExpressionElement::StringLiteral(literal) => literal.value.to_string(),
        _ => String::new(),
    }
}

/// `"a{b{c".split("{")`.
fn split_pool(call: &CallExpression<'_>) -> Option<Vec<String>> {
    let Expression::StaticMemberExpression(member) = &call.callee else { return None };

    if member.property.name != "split" {
        return None;
    }

    let Expression::StringLiteral(text) = &member.object else { return None };
    let [Argument::StringLiteral(delimiter)] = call.arguments.as_slice() else { return None };
    let parts = text.value.split(delimiter.value.as_str());

    Some(parts.map(str::to_owned).collect())
}

fn pool_indices(pool: &[String]) -> Option<Pool> {
    let index = |word: &str| pool.iter().position(|entry| entry == word).and_then(|index| i32::try_from(index).ok());
    let set = index("set")?;
    let alr = index("alr")?;
    let yes = index("yes")?;

    Some(Pool { set, set_alr: set ^ alr, alr_yes: alr ^ yes })
}

/// `extract`: a candidate solver for one top-level statement, or `None`.
fn extract(source: &str, statement: &Statement<'_>, pool: Option<Pool>, all: &[&Statement<'_>]) -> Option<String> {
    for (name, body) in function_options(source, statement) {
        if body.iter().any(is_alr_yes_call) {
            return Some(create_solver(name.text, None, None));
        }

        let Some(pool) = pool else { continue };
        let Some(solver) = pool_solver(source, name, body, pool, all) else { continue };

        return Some(solver);
    }

    None
}

/// The functions a top-level statement defines, as EJS `identifier` matches them, with their bodies.
fn function_options<'s, 'a>(
    source: &'s str,
    statement: &'s Statement<'a>,
) -> Vec<(SolverName<'s>, &'s [Statement<'a>])> {
    match statement {
        Statement::FunctionDeclaration(function) => {
            let Some(id) = &function.id else { return Vec::new() };
            let Some(body) = function.body.as_deref() else { return Vec::new() };

            if function.r#async {
                return Vec::new();
            }

            let name = SolverName { text: id.span.source_text(source), callee: Some(id.name.as_str()) };

            vec![(name, body.statements.as_slice())]
        }
        Statement::ExpressionStatement(statement) => {
            let Expression::AssignmentExpression(assignment) = &statement.expression else { return Vec::new() };
            let Expression::FunctionExpression(function) = &assignment.right else { return Vec::new() };
            let Some(body) = function.body.as_deref() else { return Vec::new() };

            if assignment.operator != AssignmentOperator::Assign || function.r#async {
                return Vec::new();
            }

            let Some(callee) = target_callee(&assignment.left) else { return Vec::new() };
            let name = SolverName { text: assignment.left.span().source_text(source), callee };

            vec![(name, body.statements.as_slice())]
        }
        Statement::VariableDeclaration(declaration) => {
            let declarators = declaration.declarations.iter();
            let has_function = declarators.clone().any(|declarator| {
                matches!(&declarator.init, Some(Expression::FunctionExpression(function)) if !function.r#async)
            });

            if !has_function {
                return Vec::new();
            }

            declarators.filter_map(|declarator| declarator_option(source, declarator)).collect()
        }
        _ => Vec::new(),
    }
}

fn declarator_option<'s, 'a>(
    source: &'s str,
    declarator: &'s oxc_ast::ast::VariableDeclarator<'a>,
) -> Option<(SolverName<'s>, &'s [Statement<'a>])> {
    let id = declarator.id.get_binding_identifier()?;
    let body = match declarator.init.as_ref()? {
        Expression::FunctionExpression(function) if !function.r#async => function.body.as_deref()?,
        Expression::ArrowFunctionExpression(arrow) if !arrow.r#async => match &arrow.body {
            ArrowFunctionBody::FunctionBody(body) => &**body,
            _ => return None,
        },
        _ => return None,
    };
    let name = SolverName { text: id.span.source_text(source), callee: Some(id.name.as_str()) };

    Some((name, body.statements.as_slice()))
}

/// The name call sites use for an assigned function; `Some(None)` for a target that has none.
#[expect(clippy::option_option, reason = "outer None rejects the target, inner None only disables findArgs")]
fn target_callee<'a>(target: &AssignmentTarget<'a>) -> Option<Option<&'a str>> {
    match target {
        AssignmentTarget::AssignmentTargetIdentifier(name) => Some(Some(name.name.as_str())),
        AssignmentTarget::StaticMemberExpression(member) => Some(Some(member.property.name.as_str())),
        AssignmentTarget::ComputedMemberExpression(member) => match &member.expression {
            Expression::Identifier(property) => Some(Some(property.name.as_str())),
            _ => Some(None),
        },
        AssignmentTarget::PrivateFieldExpression(_) => Some(None),
        _ => None,
    }
}

/// `x.y("alr", "yes")` as a statement of its own.
fn is_alr_yes_call(statement: &Statement<'_>) -> bool {
    let Statement::ExpressionStatement(statement) = statement else { return false };
    let Expression::CallExpression(call) = &statement.expression else { return false };

    if call.optional {
        return false;
    }

    let object = match &call.callee {
        Expression::StaticMemberExpression(member) if !member.optional => &member.object,
        Expression::ComputedMemberExpression(member) if !member.optional => &member.object,
        _ => return false,
    };

    if !matches!(object, Expression::Identifier(_)) {
        return false;
    }

    let [Argument::StringLiteral(first), Argument::StringLiteral(second)] = call.arguments.as_slice() else {
        return false;
    };

    first.value == "alr" && second.value == "yes"
}

/// `matchPoolSolver`.
fn pool_solver(
    source: &str,
    name: SolverName<'_>,
    body: &[Statement<'_>],
    pool: Pool,
    all: &[&Statement<'_>],
) -> Option<String> {
    if !has_new_with_true(body) {
        return None;
    }

    let key = match xor_key(body, pool)? {
        XorKey::Direct => return Some(create_solver(name.text, None, None)),
        XorKey::Key(key) => key,
    };

    if let Some(callee) = name.callee {
        if let Some(args) = call_args(source, all, callee, key) {
            return Some(create_solver(name.text, Some(&args), None));
        }
    }

    let op = body.iter().take(OP_SCAN_STATEMENTS).find_map(|statement| resolve_op(source, statement, key))?;

    Some(create_solver(name.text, None, Some(&op)))
}

fn has_new_with_true(body: &[Statement<'_>]) -> bool {
    let mut finder = NewWithTrue { is_found: false };
    for statement in body {
        finder.visit_statement(statement);
    }

    finder.is_found
}

struct NewWithTrue {
    is_found: bool,
}

impl<'a> Visit<'a> for NewWithTrue {
    fn visit_new_expression(&mut self, it: &NewExpression<'a>) {
        if self.is_found {
            return;
        }

        if let Some(second) = it.arguments.get(1) {
            self.is_found = is_true_literal(second);
        }

        walk::walk_new_expression(self, it);
    }
}

/// `true` or `!0`.
fn is_true_literal(argument: &Argument<'_>) -> bool {
    match argument {
        Argument::BooleanLiteral(literal) => literal.value,
        Argument::UnaryExpression(unary) => {
            let is_not = unary.operator == UnaryOperator::LogicalNot;
            let is_zero = matches!(&unary.argument, Expression::NumericLiteral(literal) if literal.value == 0.0);

            is_not && is_zero
        }
        _ => false,
    }
}

/// `findXorValue`.
fn xor_key(body: &[Statement<'_>], pool: Pool) -> Option<XorKey> {
    let mut finder = XorFinder { pool, found: None };
    for statement in body {
        finder.visit_statement(statement);
    }

    finder.found
}

struct XorFinder {
    pool: Pool,
    found: Option<XorKey>,
}

impl XorFinder {
    fn check(&self, call: &CallExpression<'_>) -> Option<XorKey> {
        let property = match &call.callee {
            Expression::ComputedMemberExpression(member) => &member.expression,
            _ => return None,
        };
        let [first, second, ..] = call.arguments.as_slice() else { return None };
        let k1 = position(property)?;
        let k2 = position(first.as_expression()?)?;
        let k3 = position(second.as_expression()?)?;
        let (v1, v2, v3) = (to_int32(k1.value), to_int32(k2.value), to_int32(k3.value));

        if (v1 ^ v2) != self.pool.set_alr || (v2 ^ v3) != self.pool.alr_yes {
            return None;
        }

        if !k1.is_xor && !k2.is_xor && !k3.is_xor {
            return Some(XorKey::Direct);
        }

        Some(XorKey::Key(v1 ^ self.pool.set))
    }
}

impl<'a> Visit<'a> for XorFinder {
    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if self.found.is_some() {
            return;
        }

        self.found = self.check(it);

        walk::walk_call_expression(self, it);
    }
}

/// `getPosition`: a pool index written as `5`, `x[5]` or `5 ^ y`.
fn position(expression: &Expression<'_>) -> Option<Position> {
    match expression {
        Expression::NumericLiteral(literal) => Some(Position { value: literal.value, is_xor: false }),
        Expression::ComputedMemberExpression(member) => position(&member.expression),
        Expression::BinaryExpression(binary) if binary.operator == BinaryOperator::BitwiseXOR => {
            let value = numeric(&binary.right).or_else(|| numeric(&binary.left))?;

            Some(Position { value, is_xor: true })
        }
        _ => None,
    }
}

fn numeric(expression: &Expression<'_>) -> Option<f64> {
    let Expression::NumericLiteral(literal) = expression else { return None };

    Some(literal.value)
}

/// `findArgs`: the leading numeric arguments some call site passes to the solver for this key.
fn call_args(source: &str, all: &[&Statement<'_>], callee: &str, key: i32) -> Option<Vec<String>> {
    let mut finder = ArgsFinder { source, callee, key, found: None };

    for statement in all {
        finder.visit_statement(statement);

        if finder.found.is_some() {
            break;
        }
    }

    finder.found
}

struct ArgsFinder<'s> {
    source: &'s str,
    callee: &'s str,
    key: i32,
    found: Option<Vec<String>>,
}

impl ArgsFinder<'_> {
    #[expect(clippy::float_cmp, reason = "EJS compares these JS numbers with `===`; they are integer literals")]
    fn check(&self, call: &CallExpression<'_>) -> Option<Vec<String>> {
        if callee_name(&call.callee)? != self.callee {
            return None;
        }

        let first = call.arguments.first()?;
        let Argument::NumericLiteral(first) = first else { return None };
        let key = f64::from(self.key);

        if let Some(Argument::NumericLiteral(second)) = call.arguments.get(1) {
            let is_xor = (to_int32(first.value) ^ to_int32(second.value)) == self.key;
            let is_sum = first.value + second.value == key;
            let is_difference = first.value - second.value == key;

            if is_xor || is_sum || is_difference {
                let texts = [first.span, second.span].map(|span| span.source_text(self.source).to_owned());
                return Some(texts.to_vec());
            }
        }

        if first.value != key {
            return None;
        }

        Some(vec![first.span.source_text(self.source).to_owned()])
    }
}

impl<'a> Visit<'a> for ArgsFinder<'_> {
    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if self.found.is_some() {
            return;
        }

        self.found = self.check(it);

        walk::walk_call_expression(self, it);
    }
}

/// `getCalleeName`.
fn callee_name<'a>(callee: &Expression<'a>) -> Option<&'a str> {
    match callee {
        Expression::Identifier(name) => Some(name.name.as_str()),
        Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
        Expression::ComputedMemberExpression(member) => match &member.expression {
            Expression::Identifier(name) => Some(name.name.as_str()),
            _ => None,
        },
        Expression::SequenceExpression(sequence) => callee_name(sequence.expressions.last()?),
        _ => None,
    }
}

/// `resolveOp`: JS that sets the pool slot the solver reads, so that it decodes `key`.
fn resolve_op(source: &str, statement: &Statement<'_>, key: i32) -> Option<String> {
    let init = match statement {
        Statement::VariableDeclaration(declaration) => {
            declaration.declarations.iter().find_map(|declarator| declarator.init.as_ref())?
        }
        Statement::ExpressionStatement(statement) => match &statement.expression {
            Expression::AssignmentExpression(assignment) => &assignment.right,
            _ => return None,
        },
        _ => return None,
    };

    if init.is_member_expression() {
        return Some(format!("{} = {key}", init.span().source_text(source)));
    }

    let Expression::BinaryExpression(binary) = init else { return None };
    let is_left_member = binary.left.is_member_expression();
    let (slot, literal) = if is_left_member { (&binary.left, &binary.right) } else { (&binary.right, &binary.left) };

    if !slot.is_member_expression() {
        return None;
    }

    let value = numeric(literal)?;
    let key_number = f64::from(key);
    let slot_value = match binary.operator {
        BinaryOperator::Remainder => {
            if value > key_number {
                key_number
            } else {
                key_number + value
            }
        }
        BinaryOperator::Subtraction => {
            if is_left_member {
                key_number + value
            } else {
                value - key_number
            }
        }
        BinaryOperator::BitwiseXOR => f64::from(key ^ to_int32(value)),
        BinaryOperator::Addition => key_number - value,
        BinaryOperator::BitwiseAnd | BinaryOperator::BitwiseOR => key_number,
        _ => return None,
    };

    Some(format!("{} = {}", slot.span().source_text(source), js_number(slot_value)))
}

/// `createSolver`.
fn create_solver(name: &str, args: Option<&[String]>, op: Option<&str>) -> String {
    let mut solver = String::from("({sig, n}) => {\n  ");

    if let Some(op) = op {
        solver.push_str(op);
        solver.push_str(";\n  ");
    }

    solver.push_str("const url = (");
    solver.push_str(name);
    solver.push_str(")(");

    for arg in args.unwrap_or_default() {
        solver.push_str(arg);
        solver.push_str(", ");
    }

    solver
        .push_str("\"https://youtube.com/watch?v=yt-dlp-wins\", \"s\", sig ? encodeURIComponent(sig) : undefined);\n");
    solver.push_str(SOLVER_TAIL);
    solver
}

/// The player with the kept statements of its closure, followed by the `_result` assignments.
fn render(source: &str, body: &FunctionBody<'_>, kept: &[&Statement<'_>], solvers: &Solvers) -> String {
    let open = body.span.start as usize + 1;
    let close = (body.span.end as usize).saturating_sub(1);
    let mut out = String::with_capacity(SETUP.len() + source.len());

    out.push_str(SETUP);
    out.push_str(&source[..open]);

    for directive in &body.directives {
        push_statement(&mut out, directive.span.source_text(source));
    }

    for statement in kept {
        push_statement(&mut out, statement.span().source_text(source));
    }

    for field in ["n", "sig"] {
        push_result(&mut out, field, &solvers.candidates);
    }

    out.push_str(&source[close..]);
    out
}

/// A statement on its own line, ended by `;` so that a following `(` cannot continue it.
fn push_statement(out: &mut String, text: &str) {
    out.push_str(text);

    if !text.ends_with(';') {
        out.push(';');
    }

    out.push('\n');
}

/// `_result.<field> = multiTry([...])`, each candidate wrapped as `makeSolver` does.
fn push_result(out: &mut String, field: &str, candidates: &[String]) {
    out.push_str("_result.");
    out.push_str(field);
    out.push_str(" = ");
    out.push_str(MULTI_TRY_HEAD);

    for (index, candidate) in candidates.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }

        out.push('(');
        out.push_str(field);
        out.push_str(") => (");
        out.push_str(candidate);
        out.push_str(")({ ");
        out.push_str(field);
        out.push_str(" }).");
        out.push_str(field);
    }

    out.push_str(MULTI_TRY_TAIL);
    out.push_str(";\n");
}

/// ECMAScript `ToInt32`, which `^` applies to both operands.
#[expect(clippy::cast_possible_truncation, reason = "the value is a whole number in 0..2^32 after the reduction")]
fn to_int32(value: f64) -> i32 {
    const TWO_32: f64 = 4_294_967_296.0;

    if !value.is_finite() {
        return 0;
    }

    let wrapped = value.trunc().rem_euclid(TWO_32) as i64;

    // Reinterpreting the low 32 bits as signed is the point of `ToInt32`.
    u32::try_from(wrapped).map_or(0, u32::cast_signed)
}

/// A number as JS prints it, for the integers `resolveOp` produces.
fn js_number(value: f64) -> String {
    const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

    if value.fract() == 0.0 && value.abs() < MAX_EXACT {
        return format!("{value:.0}");
    }

    format!("{value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solved(player: &str) -> String {
        preprocess(player).unwrap_or_else(|error| panic!("{error}"))
    }

    #[test]
    fn drops_top_level_calls_and_keeps_helpers() {
        let player = "(function(){'use strict';var a=1;start();H=function(a,b){a.prototype=b};H();a=2})\
                      .call(this);";

        let out = solved(player);

        assert!(!out.contains("start()"), "{out}");
        assert!(out.contains("H();"), "{out}");
        assert!(out.contains("a=2;"), "{out}");
        assert!(out.contains("'use strict';"), "{out}");
        assert!(out.ends_with("}).call(this);"), "{out}");
    }

    #[test]
    fn skips_window_in_the_second_layout() {
        let player = "var _yt_player={};(function(g){var window=this;var b=1;go()})(_yt_player);";

        let out = solved(player);

        assert!(!out.contains("var window=this"), "{out}");
        assert!(out.contains("var b=1;"), "{out}");
        assert!(!out.contains("go()"), "{out}");
    }

    #[test]
    fn finds_the_alr_yes_solver() {
        let player = "(function(){var U=function(a,b,c){var d=new X(a);d.set(\"alr\",\"yes\");return d}})\
                      .call(this);";

        let out = solved(player);

        assert!(out.contains("const url = (U)(\"https://youtube.com"), "{out}");
        assert!(out.contains("(n) => (({sig, n}) =>"), "{out}");
    }

    #[test]
    fn rejects_an_unknown_layout() {
        let result = preprocess("var a = 1; var b = 2; var c = 3;");

        assert!(matches!(result, Err(JsError::Layout)), "{result:?}");
    }

    #[test]
    fn int32_wraps_like_js() {
        assert_eq!(to_int32(4_294_967_297.0), 1);
        assert_eq!(to_int32(-1.0), -1);
        assert_eq!(to_int32(2_147_483_648.0), i32::MIN);
    }
}
