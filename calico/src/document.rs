//! The tree of components.

use std::{borrow::Cow, num::NonZeroUsize};

use crate::{
    component::{self, Calendar, ComponentKind},
    error::{LineError, StructureError, StructureErrorKind},
    fold::Folded,
    line::{self, Lines, Property, is_name},
    storage::Storage,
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
///
/// Equality ignores the position in the source.
#[derive(Debug, Clone)]
pub struct Component<'a> {
    name: Cow<'a, str>,
    source_line: Option<NonZeroUsize>,
    /// The properties of this component, not including those of its subcomponents.
    pub properties: Vec<Property<'a>>,
    /// The subcomponents.
    pub components: Vec<Component<'a>>,
}

impl PartialEq for Component<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.properties == other.properties
            && self.components == other.components
    }
}

impl Eq for Component<'_> {}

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
    /// Iterates over the calendars, which are usually the only components at this level.
    pub fn calendars(&self) -> impl Iterator<Item = View<'_, 'a, Calendar>> {
        self.components.iter().filter_map(Component::view)
    }

    /// Parses a source, failing only if its components are not properly nested.
    ///
    /// The source need not be valid UTF-8; encoding is checked when individual values are read.
    pub fn parse(source: &'a [u8]) -> Result<Self, StructureError> {
        Self::parse_with(source, Storage::Borrowed)
    }

    /// Parses a reference-counted source without copying it.
    ///
    /// The document has no lifetime, so it can outlive the scope in which `source` was received or
    /// be sent to another thread. In exchange, the entire source is kept alive for as long as any
    /// unmodified property is.
    ///
    /// ```
    /// use bytes::Bytes;
    /// use calico::{Document, component::Event, property::Summary};
    ///
    /// fn receive() -> Document<'static> {
    ///     let source = Bytes::from("BEGIN:VEVENT\r\nSUMMARY:Lunch\r\nEND:VEVENT\r\n");
    ///     Document::parse_bytes(source).unwrap()
    /// }
    ///
    /// let document = receive();
    /// let event = document.components[0].view::<Event>().unwrap();
    /// assert_eq!(event.get::<Summary>()?.unwrap().value, "Lunch");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[cfg(feature = "bytes")]
    pub fn parse_bytes(source: bytes::Bytes) -> Result<Document<'static>, StructureError> {
        Document::parse_with(&source, |line| Storage::Shared(source.slice_ref(line)))
    }

    /// Parses a source, using `store` to retain its lines.
    fn parse_with<'s>(
        source: &'s [u8],
        store: impl Fn(&'s [u8]) -> Storage<'a>,
    ) -> Result<Self, StructureError> {
        let mut document = Self::default();
        let mut open: Vec<(NonZeroUsize, Component<'a>)> = Vec::new();

        for (source_line, content) in Lines::new(source) {
            let err = |kind| StructureError { source_line, kind };
            let mut skip = |reason| {
                document.skipped.push(SkippedLine {
                    source_line,
                    content: store(content).unfold(),
                    reason,
                })
            };

            let property = match Property::parse(store(content), source_line) {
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
                let name = component_name(store(content));
                let mut component = Component::from_name(name);
                component.source_line = Some(source_line);
                open.push((source_line, component));
            } else if property.is_named("END") {
                let found = component_name(Storage::Borrowed(content));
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
fn component_name(line: Storage<'_>) -> Cow<'_, str> {
    fn parse(line: &[u8]) -> Cow<'_, str> {
        let start = line.iter().position(|&b| b == b':').map_or(0, |i| i + 1);
        match Folded(&line[start..]).unfold() {
            Cow::Borrowed(bytes) => String::from_utf8_lossy(bytes.trim_ascii()),
            Cow::Owned(bytes) => String::from_utf8_lossy(bytes.trim_ascii())
                .into_owned()
                .into(),
        }
    }

    match line {
        Storage::Borrowed(line) => parse(line),
        line => component::detach_name(parse(&line)),
    }
}

impl<'a> Component<'a> {
    /// Creates an empty component of kind `C`.
    ///
    /// ```
    /// use calico::{Component, component::Event, property::Summary};
    ///
    /// let mut event = Component::of::<Event>();
    /// event.view_mut::<Event>().unwrap().set::<Summary>(&"Lunch".into());
    /// assert_eq!(event.name(), "VEVENT");
    /// ```
    pub fn of<C: ComponentKind>() -> Self {
        const { assert!(is_name(C::NAME), "invalid component name") }

        Self::from_name(Cow::Borrowed(C::NAME))
    }

    /// Creates an empty component whose name need not be known at compile time.
    ///
    /// Where the name is known, prefer [`Component::of`].
    pub fn new(name: &Name) -> Self {
        Self::from_name(name.as_str().to_owned().into())
    }

    fn from_name(name: Cow<'a, str>) -> Self {
        Self {
            name,
            source_line: None,
            properties: Vec::new(),
            components: Vec::new(),
        }
    }

    /// The name of this component as written, e.g. `VEVENT`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns `true` iff this component has the given name, ignoring case.
    pub fn is_named(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    /// The 1-based line number at which this component begins, or `None` if it did not come from a
    /// source.
    pub fn source_line(&self) -> Option<NonZeroUsize> {
        self.source_line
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

    /// Detaches the component from its source. If the source is a `Bytes`, this copies nothing, and
    /// the component continues to keep the source alive.
    pub fn into_owned(self) -> Component<'static> {
        Component {
            name: component::detach_name(self.name),
            source_line: self.source_line,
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
