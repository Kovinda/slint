// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Selectors over logical elements, independent of the renderer's item tree.

use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    Parent,
    Ancestor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Atom<'a> {
    Type(&'a str),
    Id(&'a str),
    Class(&'a str),
    State(&'a str),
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
pub(crate) struct Selector<'a> {
    parts: Vec<Vec<Atom<'a>>>,
    relations: Vec<Relation>,
    specificity: (usize, usize, usize),
}

impl<'a> Selector<'a> {
    pub fn parse(mut input: &'a str) -> Result<Self, InvalidSelector> {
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
                        Atom::Id(name)
                    }
                    "." => {
                        result.specificity.1 += 1;
                        Atom::Class(name)
                    }
                    ":" if matches!(name, "hover" | "pressed" | "disabled" | "focus") => {
                        result.specificity.1 += 1;
                        Atom::State(name)
                    }
                    ":" => return Err(InvalidSelector),
                    _ => {
                        result.specificity.2 += 1;
                        Atom::Type(name)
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
                    Atom::Type(name) => element.type_name == *name,
                    Atom::Id(name) => element.id == *name,
                    Atom::Class(name) => element.classes.contains(name),
                    Atom::State(name) => element.states.contains(name),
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
}
