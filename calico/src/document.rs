//! The tree of components.

use std::{borrow::Cow, num::NonZeroUsize};

use crate::{
    component::ComponentKind,
    error::{LineError, StructureError, StructureErrorKind},
    fold::Folded,
    line::{self, Lines, Property},
    value::Name,
    view::{View, ViewMut},
};

/// The deepest permitted nesting of components. RFC 5545 and its extensions never exceed four;
/// the limit keeps hostile input from exhausting the stack.
const MAX_DEPTH: usize = 64;

/// A parsed iCalendar source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document<'a> {
    /// The top-level components, which are normally all `VCALENDAR`.
    pub components: Vec<Component<'a>>,
    /// Lines which could not be placed in the tree, and so will not be written.
    pub skipped: Vec<SkippedLine<'a>>,
}

/// A component and its contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Component<'a> {
    name: Cow<'a, str>,
    /// The properties of this component, not including those of its subcomponents.
    pub properties: Vec<Property<'a>>,
    /// The subcomponents.
    pub components: Vec<Component<'a>>,
}

/// A line which could not be placed in the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedLine<'a> {
    /// The 1-based line number in the source.
    pub source_line: NonZeroUsize,
    /// The content of the line, with folds removed.
    pub content: Cow<'a, [u8]>,
    /// Why the line was skipped.
    pub reason: SkipReason,
}

/// The reason a line was skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SkipReason {
    /// The line is not a property.
    #[error(transparent)]
    Malformed(#[from] LineError),
    /// The line is a property, but does not belong to a component.
    #[error("property occurs outside of any component")]
    OutsideComponent,
}

impl<'a> Document<'a> {
    /// Parses a source, failing only if its components are not properly nested.
    ///
    /// The source need not be valid UTF-8; encoding is checked when individual values are read.
    pub fn parse(source: &'a [u8]) -> Result<Self, StructureError> {
        let mut document = Self::default();
        let mut open: Vec<(NonZeroUsize, Component<'a>)> = Vec::new();

        for (source_line, content) in Lines::new(source) {
            let err = |kind| StructureError { source_line, kind };
            let mut skip = |reason| {
                document.skipped.push(SkippedLine {
                    source_line,
                    content: Folded(content).unfold(),
                    reason,
                })
            };

            let property = match Property::parse(content, source_line) {
                Ok(property) => property,
                Err(error) => {
                    skip(error.into());
                    continue;
                }
            };

            if property.is_named("BEGIN") {
                if open.len() == MAX_DEPTH {
                    return Err(err(StructureErrorKind::TooDeep));
                }
                open.push((source_line, Component::from_name(component_name(content))));
            } else if property.is_named("END") {
                let found = component_name(content);
                let Some((_, component)) = open.pop() else {
                    return Err(err(StructureErrorKind::UnexpectedEnd {
                        found: found.into_owned(),
                    }));
                };
                if !component.name.eq_ignore_ascii_case(&found) {
                    return Err(err(StructureErrorKind::MismatchedEnd {
                        expected: component.name.into_owned(),
                        found: found.into_owned(),
                    }));
                }
                match open.last_mut() {
                    Some((_, parent)) => parent.components.push(component),
                    None => document.components.push(component),
                }
            } else if let Some((_, component)) = open.last_mut() {
                component.properties.push(property);
            } else {
                skip(SkipReason::OutsideComponent);
            }
        }

        match open.pop() {
            Some((source_line, component)) => Err(StructureError {
                source_line,
                kind: StructureErrorKind::Unterminated {
                    name: component.name.into_owned(),
                },
            }),
            None => Ok(document),
        }
    }

    /// Serializes the document.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for component in &self.components {
            component.write_to(&mut out);
        }
        out
    }
}

/// Extracts the component name from a well-formed `BEGIN` or `END` line.
fn component_name(content: &[u8]) -> Cow<'_, str> {
    let start = content.iter().position(|&b| b == b':').map_or(0, |i| i + 1);
    match Folded(&content[start..]).unfold() {
        Cow::Borrowed(bytes) => String::from_utf8_lossy(bytes.trim_ascii()),
        Cow::Owned(bytes) => String::from_utf8_lossy(bytes.trim_ascii())
            .into_owned()
            .into(),
    }
}

impl<'a> Component<'a> {
    /// Creates an empty component.
    pub fn new(name: &Name) -> Self {
        Self::from_name(name.as_str().to_owned().into())
    }

    fn from_name(name: Cow<'a, str>) -> Self {
        Self {
            name,
            properties: Vec::new(),
            components: Vec::new(),
        }
    }

    /// The name of this component as written, e.g. `VEVENT`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns typed access to this component, or `None` if it is not a `C`.
    pub fn view<C: ComponentKind>(&self) -> Option<View<'_, 'a, C>> {
        self.name
            .eq_ignore_ascii_case(C::NAME)
            .then(|| View::new(self))
    }

    /// Returns typed mutable access to this component, or `None` if it is not a `C`.
    pub fn view_mut<C: ComponentKind>(&mut self) -> Option<ViewMut<'_, 'a, C>> {
        self.name
            .eq_ignore_ascii_case(C::NAME)
            .then(|| ViewMut::new(self))
    }

    /// Detaches the component from its source.
    pub fn into_owned(self) -> Component<'static> {
        Component {
            name: self.name.into_owned().into(),
            properties: self
                .properties
                .into_iter()
                .map(Property::into_owned)
                .collect(),
            components: self
                .components
                .into_iter()
                .map(Component::into_owned)
                .collect(),
        }
    }

    /// Serializes the component, appending to `out`.
    pub fn write_to(&self, out: &mut Vec<u8>) {
        line::write_folded(format!("BEGIN:{}", self.name).as_bytes(), out);
        for property in &self.properties {
            property.write_to(out);
        }
        for component in &self.components {
            component.write_to(out);
        }
        line::write_folded(format!("END:{}", self.name).as_bytes(), out);
    }
}
