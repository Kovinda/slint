// Copyright © SixtyFPS GmbH <info@slint.dev>
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Selectors over logical elements, independent of the renderer's item tree.

use crate::graphics::{GradientStop, LinearGradientBrush};
use crate::{Brush, Color};
use alloc::{boxed::Box, vec::Vec};

/// Application policy for the final cascaded paint, including fallback bindings.
///
/// The callback must not mutate the stylesheet or evaluate the same paint binding recursively.
pub type PaintFilter = dyn Fn(&str, &str, &Brush) -> Brush;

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

#[derive(Clone, Debug)]
pub enum Value {
    Paint(Brush),
    Length(f32),
    Integer(i32),
    Text(crate::SharedString),
}

#[derive(Default)]
pub struct Stylesheet(Vec<(Selector, Vec<(&'static str, Value)>)>);

fn color(source: &str, variable: &impl Fn(&str) -> Option<Color>) -> Result<Color, &'static str> {
    if let Some(name) = source.strip_prefix('@') {
        return variable(name.trim()).ok_or("unknown color variable");
    }
    if let Some(name) = source.strip_prefix("var(--").and_then(|s| s.strip_suffix(')')) {
        return variable(name.trim()).ok_or("unknown color variable");
    }
    if source == "transparent" {
        return Ok(Color::default());
    }
    let hex = source.strip_prefix('#').ok_or("expected a hex color")?;
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid hex color");
    }
    let v = u32::from_str_radix(hex, 16).map_err(|_| "invalid hex color")?;
    match hex.len() {
        6 => Ok(Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)),
        8 => Ok(Color::from_argb_u8(v as u8, (v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8)),
        _ => Err("expected #RRGGBB or #RRGGBBAA"),
    }
}

fn background(
    source: &str,
    variable: &impl Fn(&str) -> Option<Color>,
) -> Result<Brush, &'static str> {
    let Some(body) = source.strip_prefix("linear-gradient(").and_then(|s| s.strip_suffix(')'))
    else {
        return color(source, variable).map(Brush::from);
    };
    let mut args = body.split(',').map(str::trim).peekable();
    let direction = args.peek().ok_or("empty gradient")?;
    let angle = match *direction {
        "to top" => Some(0.),
        "to right" => Some(90.),
        "to bottom" => Some(180.),
        "to left" => Some(270.),
        direction => direction
            .strip_suffix("deg")
            .map(|angle| angle.trim().parse::<f32>().map_err(|_| "invalid gradient angle"))
            .transpose()?,
    };
    if angle.is_some() {
        args.next();
    }
    let angle = angle.unwrap_or(180.);
    if !angle.is_finite() {
        return Err("invalid gradient angle");
    }
    let mut stops = Vec::new();
    for arg in args {
        let (ink, at) = if let Some(percent) = arg.strip_suffix('%') {
            let (ink, position) =
                percent.rsplit_once(char::is_whitespace).ok_or("invalid gradient stop")?;
            let position = position.parse::<f32>().map_err(|_| "invalid gradient stop")?;
            if !(0. ..=100.).contains(&position) {
                return Err("gradient stops must be between 0% and 100%");
            }
            (ink.trim_end(), Some(position / 100.))
        } else {
            (arg, None)
        };
        stops.push((color(ink, variable)?, at));
    }
    if stops.len() < 2 {
        return Err("expected at least two gradient stops");
    }
    stops[0].1.get_or_insert(0.);
    let last = stops.len() - 1;
    stops[last].1.get_or_insert(1.);
    let mut left = 0;
    let mut start: f32 = stops[0].1.unwrap_or_default();
    for right in 1..=last {
        let Some(end) = stops[right].1 else { continue };
        let end = end.max(start);
        let span = (right - left) as f32;
        for (offset, (_, at)) in stops[left + 1..=right].iter_mut().enumerate() {
            *at = Some(start + (end - start) * (offset + 1) as f32 / span);
        }
        start = end;
        left = right;
    }
    Ok(Brush::LinearGradient(LinearGradientBrush::new(
        angle,
        stops
            .into_iter()
            .map(|(color, pos)| GradientStop { color, position: pos.unwrap_or_default() }),
    )))
}

fn declaration(
    property: &str,
    source: &str,
    variable: &impl Fn(&str) -> Option<Color>,
) -> Result<(&'static str, Value), &'static str> {
    let length = || {
        let value = source
            .strip_suffix("px")
            .unwrap_or(source)
            .trim()
            .parse::<f32>()
            .map_err(|_| "expected a logical pixel length")?;
        if !value.is_finite()
            || value.abs() > 512.
            || (value < 0. && property != "letter-spacing")
            || (value == 0. && property == "font-size")
        {
            return Err("length outside the supported range");
        }
        Ok(Value::Length(value))
    };
    Ok(match property {
        "color" => ("color", Value::Paint(color(source, variable)?.into())),
        "background" => ("background", Value::Paint(background(source, variable)?)),
        "background-color" => ("background", Value::Paint(color(source, variable)?.into())),
        "border-color" => ("border-color", Value::Paint(color(source, variable)?.into())),
        "slider-size" => {
            let size = source.to_ascii_lowercase();
            if !matches!(size.as_str(), "compact" | "xs" | "s" | "m" | "l" | "xl") {
                return Err("unknown slider preset");
            }
            ("slider-size", Value::Text(size.as_str().into()))
        }
        "font-family" => {
            let text = source
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| source.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
                .unwrap_or(source);
            if text.is_empty() || text.contains(['\'', '"']) {
                return Err("expected a font family");
            }
            ("font-family", Value::Text(text.into()))
        }
        "font-weight" => {
            let weight = source.parse::<i32>().map_err(|_| "expected a numeric font weight")?;
            if !(100..=900).contains(&weight) {
                return Err("font weight must be between 100 and 900");
            }
            ("font-weight", Value::Integer(weight))
        }
        "font-size" => ("font-size", length()?),
        "letter-spacing" => ("letter-spacing", length()?),
        "border-width" => ("border-width", length()?),
        "border-radius" => ("border-radius", length()?),
        "blur-radius" => ("blur-radius", length()?),
        "spread" => ("spread", length()?),
        "opacity" | "saturation" | "fade-start" | "fade-end" => {
            let percent = source.strip_suffix('%');
            let number = percent
                .unwrap_or(source)
                .trim()
                .parse::<f32>()
                .map_err(|_| "expected a number or percentage")?;
            let value = if percent.is_some() { number / 100. } else { number };
            let max = if property == "saturation" { 3. } else { 1. };
            if !(0.0..=max).contains(&value) {
                return Err("artwork property outside the supported range");
            }
            let key = match property {
                "opacity" => "opacity",
                "saturation" => "saturation",
                "fade-start" => "fade-start",
                _ => "fade-end",
            };
            (key, Value::Length(value))
        }
        "padding" => ("padding", length()?),
        "gap" | "spacing" => ("spacing", length()?),
        "width" => ("width", length()?),
        "height" => ("height", length()?),
        _ => return Err("unsupported stylesheet property"),
    })
}

impl Stylesheet {
    pub fn parse(source: &str) -> Result<Self, &'static str> {
        Self::parse_with_variables(source, |_| None)
    }

    pub fn parse_with_variables(
        mut source: &str,
        variable: impl Fn(&str) -> Option<Color>,
    ) -> Result<Self, &'static str> {
        let mut rules = Vec::new();
        let mut stripped = alloc::string::String::new();
        if source.contains("/*") {
            while let Some((before, comment)) = source.split_once("/*") {
                let (_, rest) = comment.split_once("*/").ok_or("unterminated comment")?;
                stripped.push_str(before);
                stripped.push(' ');
                source = rest;
            }
            stripped.push_str(source);
        }
        let mut source = if stripped.is_empty() { source } else { &stripped };
        while !source.trim().is_empty() {
            let (selectors, rest) = source.split_once('{').ok_or("missing '{'")?;
            let (body, tail) = rest.split_once('}').ok_or("missing '}'")?;
            source = tail;
            for selector in selectors.split(',') {
                let selector = Selector::parse(selector).map_err(|_| "unsupported selector")?;
                let values = body
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|entry| {
                        let (key, value) = entry.split_once(':').ok_or("missing ':'")?;
                        declaration(key.trim(), value.trim(), &variable)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                rules.push((selector, values));
            }
        }
        Ok(Self(rules))
    }

    pub fn get(&self, encoded: &str, key: &str) -> Option<&Value> {
        self.matching(encoded, |path| {
            self.0
                .iter()
                .filter_map(|(selector, values)| {
                    let (_, value) = values.iter().rev().find(|(property, _)| *property == key)?;
                    selector.matches(path).then(|| (selector.specificity(), value))
                })
                .max_by_key(|(specificity, _)| *specificity)
                .map(|(_, value)| value)
        })
    }

    /// Resolve all declarations for a host control using the same cascade as Slint bindings.
    pub fn resolve(&self, encoded: &str) -> Vec<(&'static str, &Value)> {
        self.resolve_with(encoded, "")
    }

    /// Resolve an authored path and a compatibility alias in one cascade.
    pub fn resolve_with(&self, encoded: &str, alias: &str) -> Vec<(&'static str, &Value)> {
        self.matching(encoded, |path| {
            self.matching(alias, |alias_path| {
                let mut winners = alloc::collections::BTreeMap::new();
                for (selector, values) in &self.0 {
                    if selector.matches(path) || selector.matches(alias_path) {
                        let specificity = selector.specificity();
                        for (key, value) in values {
                            let entry = winners.entry(*key).or_insert((specificity, value));
                            if specificity >= entry.0 {
                                *entry = (specificity, value);
                            }
                        }
                    }
                }
                winners.into_iter().map(|(key, (_, value))| (key, value)).collect()
            })
        })
    }

    fn matching<R: Default>(&self, encoded: &str, f: impl FnOnce(&[Element<'_>]) -> R) -> R {
        if self.0.is_empty() {
            return R::default();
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
        f(&path)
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
        let Some(Value::Paint(paint)) = sheet.get("Window|||/Text|name|label|/", "color") else {
            panic!("expected a paint declaration");
        };
        assert_eq!(*paint, Color::from_argb_u8(0x80, 0x12, 0xaa, 0xbb).into());
        assert!(sheet.get("Window|||/Rectangle|||/", "color").is_none());
    }
}
