//! Walks of the regorus AST itself, with no rendering (CLOUD-2904).
//!
//! THE RENDER IS THE COST THESE REMOVE. Batten's readings of a loaded module
//! once walked `serde_json::to_value` of the AST, then [`crate::policy::ast_node::Node`]:
//! 13.3M instructions of a 54M release-build cold load, every node rendered
//! only to be read and dropped. Each walk here reads the same constructs from
//! `regorus::unstable` directly.
//!
//! **The same first match.** A rendered walk visits an object's fields in key
//! order, so where a reading reports the FIRST construct it finds, each native
//! walk below visits a node's children in that same order (a rule's `bodies`
//! before its `head`, a bracket's `index` before its `refr`), and the cases in
//! `policy`'s tests hold the two to each other over the committed corpus.

use regorus::unstable::{AssignOp, Expr, Literal, LiteralStmt, Module, Query, Rule, RuleHead};

/// The first line, in walk order, each of the three miscompile shapes appears
/// at in `module`: an unguardable `:=`, a keyed partial set, an `else` after an
/// iterating body.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refusals {
    pub(crate) unguardable: Option<u32>,
    pub(crate) keyed_set: Option<u32>,
    pub(crate) rule_else: Option<u32>,
}

impl Refusals {
    const fn done(&self) -> bool {
        self.unguardable.is_some() && self.keyed_set.is_some() && self.rule_else.is_some()
    }
}

/// [`Refusals`] for one module.
#[must_use]
pub(crate) fn refusals(module: &Module) -> Refusals {
    let mut found = Refusals::default();
    // A module's keys in order: `imports`, `package`, `policy`. Neither of the
    // first two holds a rule or a statement.
    for rule in &module.policy {
        if found.done() {
            break;
        }
        rule_refusals(rule, &mut found);
    }
    found
}

fn rule_refusals(rule: &Rule, found: &mut Refusals) {
    match rule {
        Rule::Spec { head, bodies, .. } => {
            if found.rule_else.is_none() {
                found.rule_else = else_after_iteration(bodies);
            }
            // `bodies`, then `head`.
            for body in bodies {
                if let Some(assign) = &body.assign {
                    expr_refusals(&assign.value, found);
                }
                query_refusals(&body.query, found);
            }
            head_refusals(head, found);
        }
        Rule::Default {
            args, refr, value, ..
        } => {
            for arg in args {
                expr_refusals(arg, found);
            }
            expr_refusals(refr, found);
            expr_refusals(value, found);
        }
    }
}

/// The `else` body's line, when a body before the first `else` can iterate.
fn else_after_iteration(bodies: &[regorus::unstable::RuleBody]) -> Option<u32> {
    let at = bodies.iter().position(|body| body.is_else)?;
    bodies[..at]
        .iter()
        .any(|body| query_iterates(&body.query))
        .then(|| bodies[at].span.line)
}

fn head_refusals(head: &RuleHead, found: &mut Refusals) {
    match head {
        RuleHead::Compr { refr, assign, .. } => {
            if let Some(assign) = assign {
                expr_refusals(&assign.value, found);
            }
            expr_refusals(refr, found);
        }
        RuleHead::Set { span, refr, key } => {
            if found.keyed_set.is_none() && matches!(refr.as_ref(), Expr::RefBrack { .. }) {
                found.keyed_set = Some(span.line);
            }
            if let Some(key) = key {
                expr_refusals(key, found);
            }
            expr_refusals(refr, found);
        }
        RuleHead::Func {
            refr, args, assign, ..
        } => {
            for arg in args {
                expr_refusals(arg, found);
            }
            if let Some(assign) = assign {
                expr_refusals(&assign.value, found);
            }
            expr_refusals(refr, found);
        }
    }
}

fn query_refusals(query: &Query, found: &mut Refusals) {
    for stmt in &query.stmts {
        stmt_refusals(stmt, found);
    }
}

fn stmt_refusals(stmt: &LiteralStmt, found: &mut Refusals) {
    if found.unguardable.is_none()
        && let Literal::Expr { expr, .. } = &stmt.literal
        && let Expr::AssignExpr {
            op: AssignOp::ColEq,
            lhs,
            ..
        } = expr.as_ref()
        && !matches!(lhs.as_ref(), Expr::Var { .. })
    {
        let mut vars = std::collections::BTreeSet::new();
        bound_vars(lhs, &mut vars);
        vars.remove("_");
        if vars.is_empty() {
            found.unguardable = Some(stmt.span.line);
        }
    }
    // `literal`, then `with_mods`.
    literal_refusals(&stmt.literal, found);
    for modifier in &stmt.with_mods {
        expr_refusals(&modifier.r#as, found);
        expr_refusals(&modifier.refr, found);
    }
}

fn literal_refusals(literal: &Literal, found: &mut Refusals) {
    match literal {
        Literal::SomeVars { .. } => {}
        Literal::SomeIn {
            key,
            value,
            collection,
            ..
        } => {
            expr_refusals(collection, found);
            if let Some(key) = key {
                expr_refusals(key, found);
            }
            expr_refusals(value, found);
        }
        Literal::Expr { expr, .. } | Literal::NotExpr { expr, .. } => expr_refusals(expr, found),
        Literal::Every { domain, query, .. } => {
            expr_refusals(domain, found);
            query_refusals(query, found);
        }
    }
}

/// Every child of `expr`, in its rendered key order.
fn each_child<'e>(expr: &'e Expr, mut visit: impl FnMut(Child<'e>)) {
    match expr {
        Expr::Array { items, .. } | Expr::Set { items, .. } => {
            for item in items {
                visit(Child::Expr(item));
            }
        }
        Expr::Object { fields, .. } => {
            for (_, key, value) in fields {
                visit(Child::Expr(key));
                visit(Child::Expr(value));
            }
        }
        Expr::ArrayCompr { term, query, .. } | Expr::SetCompr { term, query, .. } => {
            visit(Child::Query(query));
            visit(Child::Expr(term));
        }
        Expr::ObjectCompr {
            key, value, query, ..
        } => {
            visit(Child::Expr(key));
            visit(Child::Query(query));
            visit(Child::Expr(value));
        }
        Expr::Call { fcn, params, .. } => {
            visit(Child::Expr(fcn));
            for param in params {
                visit(Child::Expr(param));
            }
        }
        Expr::UnaryExpr { expr, .. } => visit(Child::Expr(expr)),
        Expr::RefDot { refr, .. } => visit(Child::Expr(refr)),
        Expr::RefBrack { refr, index, .. } => {
            visit(Child::Expr(index));
            visit(Child::Expr(refr));
        }
        Expr::BinExpr { lhs, rhs, .. }
        | Expr::BoolExpr { lhs, rhs, .. }
        | Expr::ArithExpr { lhs, rhs, .. }
        | Expr::AssignExpr { lhs, rhs, .. } => {
            visit(Child::Expr(lhs));
            visit(Child::Expr(rhs));
        }
        Expr::Membership {
            key,
            value,
            collection,
            ..
        } => {
            visit(Child::Expr(collection));
            if let Some(key) = key {
                visit(Child::Expr(key));
            }
            visit(Child::Expr(value));
        }
        // The scalars and `Var` are leaves.
        _ => {}
    }
}

/// A child of an expression: another expression, or a comprehension's query.
enum Child<'e> {
    Expr(&'e Expr),
    Query(&'e Query),
}

fn expr_refusals(expr: &Expr, found: &mut Refusals) {
    if found.done() {
        return;
    }
    each_child(expr, |child| match child {
        Child::Expr(inner) => expr_refusals(inner, found),
        Child::Query(query) => query_refusals(query, found),
    });
}

/// Every variable name `expr` binds, as `policy`'s rendered `bound_vars`
/// collected them: a `Var` is a leaf, everything else is searched.
pub(crate) fn bound_vars(expr: &Expr, vars: &mut std::collections::BTreeSet<String>) {
    if let Expr::Var { value, .. } = expr {
        if let Ok(name) = value.as_string() {
            vars.insert(name.to_string());
        }
        return;
    }
    each_child(expr, |child| match child {
        Child::Expr(inner) => bound_vars(inner, vars),
        Child::Query(query) => query_bound_vars(query, vars),
    });
}

fn query_bound_vars(query: &Query, vars: &mut std::collections::BTreeSet<String>) {
    for stmt in &query.stmts {
        each_literal_expr(&stmt.literal, |child| match child {
            Child::Expr(expr) => bound_vars(expr, vars),
            Child::Query(inner) => query_bound_vars(inner, vars),
        });
        for modifier in &stmt.with_mods {
            bound_vars(&modifier.r#as, vars);
            bound_vars(&modifier.refr, vars);
        }
    }
}

/// Each expression and query directly under `literal`, in key order.
fn each_literal_expr<'l>(literal: &'l Literal, mut visit: impl FnMut(Child<'l>)) {
    match literal {
        Literal::SomeVars { .. } => {}
        Literal::SomeIn {
            key,
            value,
            collection,
            ..
        } => {
            visit(Child::Expr(collection));
            if let Some(key) = key {
                visit(Child::Expr(key));
            }
            visit(Child::Expr(value));
        }
        Literal::Expr { expr, .. } | Literal::NotExpr { expr, .. } => visit(Child::Expr(expr)),
        Literal::Every { domain, query, .. } => {
            visit(Child::Expr(domain));
            visit(Child::Query(query));
        }
    }
}

/// Whether `query` can iterate: a `some`, an `every`, or a bracket indexed by a
/// variable, anywhere beneath it, comprehensions included.
fn query_iterates(query: &Query) -> bool {
    query.stmts.iter().any(|stmt| {
        if matches!(
            stmt.literal,
            Literal::SomeVars { .. } | Literal::SomeIn { .. } | Literal::Every { .. }
        ) {
            return true;
        }
        let mut found = false;
        each_literal_expr(&stmt.literal, |child| {
            found |= match child {
                Child::Expr(expr) => expr_iterates(expr),
                Child::Query(inner) => query_iterates(inner),
            };
        });
        found
            || stmt
                .with_mods
                .iter()
                .any(|modifier| expr_iterates(&modifier.r#as) || expr_iterates(&modifier.refr))
    })
}

fn expr_iterates(expr: &Expr) -> bool {
    if let Expr::RefBrack { index, .. } = expr
        && matches!(index.as_ref(), Expr::Var { .. })
    {
        return true;
    }
    let mut found = false;
    each_child(expr, |child| {
        found |= match child {
            Child::Expr(inner) => expr_iterates(inner),
            Child::Query(query) => query_iterates(query),
        };
    });
    found
}

/// A `:=` statement the guard covers, as `policy`'s rendered
/// `statement_guard` read it: its byte span, the `; v == v` checks for each
/// variable it binds, and a bare `_` renamed to a variable the guard can test.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GuardSite {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) checks: String,
    pub(crate) wildcard: Option<(usize, String)>,
}

/// Every [`GuardSite`] in `module`, from every query it holds: rule bodies,
/// heads, comprehensions and `every` alike. Their order is irrelevant: the
/// splice sorts its edits.
pub(crate) fn guard_sites(module: &Module) -> Vec<GuardSite> {
    let mut sites = Vec::new();
    each_query(module, &mut |query| {
        sites.extend(query.stmts.iter().filter_map(statement_site));
    });
    sites
}

fn statement_site(stmt: &LiteralStmt) -> Option<GuardSite> {
    let Literal::Expr { expr, .. } = &stmt.literal else {
        return None;
    };
    let Expr::AssignExpr {
        op: AssignOp::ColEq,
        lhs,
        ..
    } = expr.as_ref()
    else {
        return None;
    };
    let mut vars = std::collections::BTreeSet::new();
    bound_vars(lhs, &mut vars);
    vars.remove("_");
    let mut wildcard = None;
    if vars.is_empty() {
        let Expr::Var { span, value, .. } = lhs.as_ref() else {
            return None;
        };
        if value.as_string().ok()?.as_ref() != "_" {
            return None;
        }
        let at = usize::try_from(span.start).ok()?;
        let name = format!("__batten_defined_{at}");
        vars.insert(name.clone());
        wildcard = Some((at, name));
    }
    let mut checks = String::new();
    for var in &vars {
        checks.push_str("; ");
        checks.push_str(var);
        checks.push_str(" == ");
        checks.push_str(var);
    }
    Some(GuardSite {
        start: usize::try_from(stmt.span.start).ok()?,
        end: usize::try_from(stmt.span.end).ok()?,
        checks,
        wildcard,
    })
}

/// Every query in `module`, at any depth.
pub(crate) fn each_query<'m>(module: &'m Module, visit: &mut dyn FnMut(&'m Query)) {
    for rule in &module.policy {
        match rule.as_ref() {
            Rule::Spec { head, bodies, .. } => {
                for body in bodies {
                    if let Some(assign) = &body.assign {
                        expr_queries(&assign.value, visit);
                    }
                    query_queries(&body.query, visit);
                }
                match head {
                    RuleHead::Compr { refr, assign, .. } => {
                        if let Some(assign) = assign {
                            expr_queries(&assign.value, visit);
                        }
                        expr_queries(refr, visit);
                    }
                    RuleHead::Set { refr, key, .. } => {
                        if let Some(key) = key {
                            expr_queries(key, visit);
                        }
                        expr_queries(refr, visit);
                    }
                    RuleHead::Func {
                        refr, args, assign, ..
                    } => {
                        for arg in args {
                            expr_queries(arg, visit);
                        }
                        if let Some(assign) = assign {
                            expr_queries(&assign.value, visit);
                        }
                        expr_queries(refr, visit);
                    }
                }
            }
            Rule::Default {
                args, refr, value, ..
            } => {
                for arg in args {
                    expr_queries(arg, visit);
                }
                expr_queries(refr, visit);
                expr_queries(value, visit);
            }
        }
    }
}

fn query_queries<'m>(query: &'m Query, visit: &mut dyn FnMut(&'m Query)) {
    visit(query);
    for stmt in &query.stmts {
        each_literal_expr(&stmt.literal, |child| match child {
            Child::Expr(expr) => expr_queries(expr, visit),
            Child::Query(inner) => query_queries(inner, visit),
        });
        for modifier in &stmt.with_mods {
            expr_queries(&modifier.r#as, visit);
            expr_queries(&modifier.refr, visit);
        }
    }
}

fn expr_queries<'m>(expr: &'m Expr, visit: &mut dyn FnMut(&'m Query)) {
    each_child(expr, |child| match child {
        Child::Expr(inner) => expr_queries(inner, visit),
        Child::Query(query) => query_queries(query, visit),
    });
}
