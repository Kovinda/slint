// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Emit reactive CSS paths from the source tree before item lowering.

use crate::builtin_functions::BuiltinFunction;
use crate::element_type::{ElementType, PropertyLookupMode};
use crate::expression_tree::{Expression, NamedReference};
use crate::langtype::Type;
use crate::object_tree::{Component, ElementRc, PropertyDeclaration};
use crate::symbol_counters::SymbolCounters;
use smol_str::SmolStr;
use std::{collections::HashMap, rc::Rc};

type Contexts = HashMap<*const Component, SmolStr>;

pub(super) fn prepare(components: &[Rc<Component>], symbols: &SymbolCounters) -> Contexts {
    components
        .iter()
        .filter(|component| !component.is_global())
        .map(|component| {
            let name = unique_name(&component.root_element, "tree-css-internal-context-", symbols);
            declare_string(&component.root_element, name.clone());
            (Rc::as_ptr(component), name)
        })
        .collect()
}

pub(super) fn apply(component: &Rc<Component>, contexts: &Contexts, symbols: &SymbolCounters) {
    if let Some(name) = contexts.get(&Rc::as_ptr(component)) {
        let root = &component.root_element;
        visit(root, None, Some((component.id.as_str(), name)), contexts, symbols);
    }
}

fn unique_name(element: &ElementRc, prefix: &str, symbols: &SymbolCounters) -> SmolStr {
    let element = element.borrow();
    loop {
        let name = symbols.generate_name(prefix);
        if !element.lookup_property(&name, PropertyLookupMode::InternalName).is_valid() {
            return name;
        }
    }
}

fn declare_string(element: &ElementRc, name: SmolStr) {
    element
        .borrow_mut()
        .property_declarations
        .insert(name, PropertyDeclaration { property_type: Type::String, ..Default::default() });
}

fn append(lhs: Expression, rhs: Expression) -> Expression {
    Expression::BinaryExpression {
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
        op: '+',
        source_location: None,
    }
}

fn string(value: impl Into<SmolStr>) -> Expression {
    Expression::StringLiteral(value.into())
}

fn property(element: &ElementRc, name: impl Into<SmolStr>) -> Expression {
    Expression::PropertyReference(NamedReference::new(element, name.into()))
}

fn builtin(function: BuiltinFunction, arguments: Vec<Expression>) -> Expression {
    Expression::FunctionCall { function: function.into(), arguments, source_location: None }
}

fn metadata(element: &ElementRc, name: &str) -> Expression {
    let storage_name = {
        let element = element.borrow();
        let lookup = element.lookup_property(name, PropertyLookupMode::ComponentLocal);
        if lookup.property_type != Type::String {
            return string("");
        }
        lookup.internal_name.unwrap_or_else(|| lookup.resolved_name.as_ref().into())
    };
    let mut value = property(element, storage_name);
    for delimiter in ["/", "|"] {
        value =
            builtin(BuiltinFunction::StringReplaceAll, vec![value, string(delimiter), string(" ")]);
    }
    value
}

fn visit(
    element: &ElementRc,
    parent: Option<NamedReference>,
    root: Option<(&str, &SmolStr)>,
    contexts: &Contexts,
    symbols: &SymbolCounters,
) {
    let (type_name, id, base_context, text, children) = {
        let e = element.borrow();
        let info = e.debug.first();
        let (type_name, id) = (
            root.map(|(name, _)| name)
                .or_else(|| info.map(|info| info.type_name.as_str()))
                .unwrap_or(""),
            info.and_then(|info| info.qualified_id.as_deref())
                .and_then(|id| id.rsplit_once("::").map(|(_, id)| id))
                .unwrap_or(""),
        );
        let base_context = match &e.base_type {
            ElementType::Component(base) => contexts.get(&Rc::as_ptr(base)).cloned(),
            _ => None,
        };
        (
            type_name.to_owned(),
            id.to_owned(),
            base_context,
            e.builtin_type().is_some_and(|ty| ty.name == "Text"),
            e.children.clone(),
        )
    };
    let segment = append(
        append(
            append(string(format!("{type_name}|{id}|")), metadata(element, "css-class")),
            string("|"),
        ),
        append(metadata(element, "css-state"), string("/")),
    );
    let path = if let Some((_, inherited)) = root {
        let inherited = property(element, inherited.clone());
        Expression::Condition {
            condition: Box::new(builtin(BuiltinFunction::StringIsEmpty, vec![inherited.clone()])),
            true_expr: Box::new(segment),
            false_expr: Box::new(inherited),
            source_location: None,
        }
    } else if let Some(parent) = parent {
        append(Expression::PropertyReference(parent), segment)
    } else {
        segment
    };
    let name = unique_name(element, "tree-css-internal-path-", symbols);
    declare_string(element, name.clone());
    element.borrow_mut().set_binding(name.clone(), path.into());
    if let Some(base_context) = base_context {
        let context = property(element, name.clone());
        element.borrow_mut().set_binding(base_context, context.into());
    }
    if text {
        let elem = element.borrow();
        if let Some(binding) = elem.binding_cell_including_synthetic("color") {
            let mut binding = binding.borrow_mut();
            if binding.two_way_bindings.is_empty()
                && !matches!(binding.expression, Expression::Invalid)
            {
                let fallback = core::mem::take(&mut binding.expression);
                binding.expression = builtin(
                    BuiltinFunction::TreeCssColor,
                    vec![property(element, name.clone()), fallback],
                );
            }
        }
    }
    for child in children {
        visit(&child, Some(NamedReference::new(element, name.clone())), None, contexts, symbols);
    }
}
