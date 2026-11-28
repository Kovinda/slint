// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Selectors over logical elements, independent of the renderer's item tree.

use crate::{Brush, Color};
use alloc::{boxed::Box, vec::Vec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    Parent,
    Ancestor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Atom {
    Type(Box<str>),
    Id(Box<str>),
    Class(Box<str>),
    State(Box<str>),
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Element<'a> {
    pub type_name: &'a str,
    pub id: &'a str,
    pub classes: &'a [&'a str],
    pub states: &'a [&'a str],
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct InvalidSelector;

#[derive(Debug)]
pub(crate) struct Selector {
    parts: Vec<Vec<Atom>>,
    relations: Vec<Relation>,
    specificity: (usize, usize, usize),
}

impl Selector {
    pub fn parse(mut input: &str) -> Result<Self, InvalidSelector> {
        let mut result = Self { parts: Vec::new(), relations: Vec::new(), specificity: (0, 0, 0) };
        input = input.trim();
        loop {
            let (compound, tail) = input.split_at(
                input.find(|c: char| c.is_ascii_whitespace() || c == '>').unwrap_or(input.len()),
            );
            if compound.is_empty() {
                return Err(InvalidSelector);
            }
            let mut atoms = Vec::new();
            let mut rest = compound;
            if let Some(after_star) = rest.strip_prefix('*') {
                rest = after_star;
                if rest.starts_with(|c: char| !matches!(c, '#' | '.' | ':')) {
                    return Err(InvalidSelector);
                }
            }
            while !rest.is_empty() {
                let (prefix, name_and_tail) = match rest.as_bytes()[0] {
                    b'#' | b'.' | b':' => (&rest[..1], &rest[1..]),
                    _ if atoms.is_empty() => ("", rest),
                    _ => return Err(InvalidSelector),
                };
                let (name, after) = name_and_tail.split_at(
                    name_and_tail
                        .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                        .unwrap_or(name_and_tail.len()),
                );
                if name.is_empty() {
                    return Err(InvalidSelector);
                }
                let atom = match prefix {
                    "#" => {
                        result.specificity.0 += 1;
                        Atom::Id(name.into())
                    }
                    "." => {
                        result.specificity.1 += 1;
                        Atom::Class(name.into())
                    }
                    ":" if matches!(name, "hover" | "pressed" | "disabled" | "focus") => {
                        result.specificity.1 += 1;
                        Atom::State(name.into())
                    }
                    ":" => return Err(InvalidSelector),
                    _ => {
                        result.specificity.2 += 1;
                        Atom::Type(name.into())
                    }
                };
                atoms.push(atom);
                rest = after;
            }
            result.parts.push(atoms);
            input = tail.trim_start();
            if input.is_empty() {
                return Ok(result);
            }
            if let Some(tail) = input.strip_prefix('>') {
                result.relations.push(Relation::Parent);
                input = tail.trim_start();
            } else {
                result.relations.push(Relation::Ancestor);
            }
        }
    }

    pub fn specificity(&self) -> (usize, usize, usize) {
        self.specificity
    }

    /// Match a target and its ancestors, ordered from the root to the target.
    pub fn matches(&self, path: &[Element<'_>]) -> bool {
        let Some(target) = path.len().checked_sub(1) else { return false };
        // Track the possible positions of each part from right to left. A
        // greedy match can miss a farther ancestor that satisfies a child rule.
        let mut positions = alloc::vec![false; path.len()];
        positions[target] = true;
        for part in (0..self.parts.len()).rev() {
            for (position, element) in positions.iter_mut().zip(path) {
                *position &= self.parts[part].iter().all(|atom| match atom {
                    Atom::Type(name) => element.type_name == name.as_ref(),
                    Atom::Id(name) => element.id == name.as_ref(),
                    Atom::Class(name) => element.classes.contains(&name.as_ref()),
                    Atom::State(name) => element.states.contains(&name.as_ref()),
                });
            }
            if part == 0 {
                return positions.contains(&true);
            }
            let mut right = positions[target];
            let mut ancestor = false;
            for index in (0..target).rev() {
                ancestor |= right;
                let old = positions[index];
                positions[index] = match self.relations[part - 1] {
                    Relation::Parent => right,
                    Relation::Ancestor => ancestor,
                };
                right = old;
            }
            positions[target] = false;
        }
        false
    }
}

#[derive(Default)]
pub(crate) struct Stylesheet(Vec<(Selector, Color)>);

impl Stylesheet {
    pub(crate) fn parse(mut source: &str) -> Result<Self, &'static str> {
        let mut rules = Vec::new();
        while !source.trim().is_empty() {
            let (selectors, rest) = source.split_once('{').ok_or("missing '{'")?;
            let (body, tail) = rest.split_once('}').ok_or("missing '}'")?;
            source = tail;
            let mut color = None;
            for declaration in body.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let (property, value) = declaration.split_once(':').ok_or("missing ':'")?;
                if property.trim() != "color" {
                    return Err("only the 'color' property is supported");
                }
                let value = value.trim();
                let hex = value.strip_prefix('#').ok_or("expected a hex color")?;
                let value = u32::from_str_radix(hex, 16).map_err(|_| "invalid hex color")?;
                color = Some(match hex.len() {
                    6 => Color::from_rgb_u8((value >> 16) as u8, (value >> 8) as u8, value as u8),
                    8 => Color::from_argb_u8(
                        value as u8,
                        (value >> 24) as u8,
                        (value >> 16) as u8,
                        (value >> 8) as u8,
                    ),
                    _ => return Err("expected #RRGGBB or #RRGGBBAA"),
                });
            }
            let color = color.ok_or("expected a color declaration")?;
            for selector in selectors.split(',') {
                rules.push((Selector::parse(selector).map_err(|_| "unsupported selector")?, color));
            }
        }
        Ok(Self(rules))
    }

    pub(crate) fn color(&self, encoded: &str, fallback: Brush) -> Brush {
        if self.0.is_empty() {
            return fallback;
        }
        let path: Vec<_> = encoded
            .split('/')
            .filter(|node| !node.is_empty())
            .filter_map(|node| {
                let mut fields = node.split('|');
                Some((
                    fields.next()?,
                    fields.next()?,
                    fields.next()?.split_ascii_whitespace().collect::<Vec<_>>(),
                    fields.next()?.split_ascii_whitespace().collect::<Vec<_>>(),
                ))
            })
            .collect();
        let path: Vec<_> = path
            .iter()
            .map(|(type_name, id, classes, states)| Element { type_name, id, classes, states })
            .collect();
        self.0
            .iter()
            .filter(|(selector, _)| selector.matches(&path))
            .max_by_key(|(selector, _)| selector.specificity())
            .map_or(fallback, |(_, color)| (*color).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_live_state_and_authored_ancestry() {
        let rule = Selector::parse(".popup > .row Button:hover Text.label").unwrap();
        let mut path = [
            Element { classes: &["popup"], ..Default::default() },
            Element { classes: &["row"], ..Default::default() },
            Element { type_name: "Button", states: &["hover"], ..Default::default() },
            Element { type_name: "Text", classes: &["label"], ..Default::default() },
        ];
        assert!(rule.matches(&path));
        path[2].states = &[];
        assert!(!rule.matches(&path));
        path[2].states = &["hover"];
        assert!(!rule.matches(&[path[0], path[2], path[3]]));
    }

    #[test]
    fn does_not_discard_a_farther_matching_ancestor() {
        let rule = Selector::parse(".outer > .row #label").unwrap();
        let path = [
            Element { classes: &["outer"], ..Default::default() },
            Element { classes: &["row"], ..Default::default() },
            Element { classes: &["row"], ..Default::default() },
            Element { id: "label", ..Default::default() },
        ];
        assert!(rule.matches(&path));
        assert_eq!(rule.specificity(), (1, 2, 0));
    }

    #[test]
    fn rejects_malformed_or_unsupported_syntax() {
        for source in ["", ">", "Text >", "Text > > Text", ".x,", "#", ":not(.row)", "*Text"] {
            assert_eq!(Selector::parse(source).unwrap_err(), InvalidSelector, "{source}");
        }
    }

    #[test]
    fn color_cascade_uses_specificity_then_source_order() {
        let sheet = Stylesheet::parse(
            "Text, .icon { color: #0000ff } #name { color: #ff0000 }
             #name { color: #12aabb80 } Text.label { color: #ffffff }",
        )
        .unwrap();
        let fallback = Brush::SolidColor(Color::from_rgb_u8(1, 2, 3));
        assert_eq!(
            sheet.color("Window|||/Text|name|label|/", fallback.clone()),
            Color::from_argb_u8(0x80, 0x12, 0xaa, 0xbb).into()
        );
        assert_eq!(sheet.color("Window|||/Rectangle|||/", fallback.clone()), fallback);
    }
}
