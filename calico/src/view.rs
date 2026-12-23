//! Typed access to components.

use std::marker::PhantomData;

use crate::{
    codec::{self, Codec, LenientCodec},
    component::{ChildOf, ComponentKind},
    document::Component,
    error::{ReadError, ReadErrorKind},
    line::Property,
    property::{CheckedIn, ManyIn, OnceIn, PropertyKind, RequiredIn},
    validate::Violation,
};

type ValueOf<'t, P> = <<P as PropertyKind>::Codec as Codec>::Value<'t>;
type LenientOf<'t, P> = <<P as PropertyKind>::Codec as LenientCodec>::Lenient<'t>;

/// A value together with the property it was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading<'t, 'a, T> {
    /// The value.
    pub value: T,
    /// The property.
    pub property: &'t Property<'a>,
}

/// Typed access to a component of kind `C`.
#[derive(Debug)]
pub struct View<'t, 'a, C> {
    component: &'t Component<'a>,
    kind: PhantomData<C>,
}

impl<C> Clone for View<'_, '_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for View<'_, '_, C> {}

pub(crate) fn read<'t, 'a, P: PropertyKind, T>(
    property: &'t Property<'a>,
    read: impl FnOnce(&'t Property<'a>) -> Result<T, ReadErrorKind>,
) -> Result<Reading<'t, 'a, T>, ReadError> {
    match read(property) {
        Ok(value) => Ok(Reading { value, property }),
        Err(kind) => Err(ReadError::new(P::NAME, property, kind)),
    }
}

impl<'t, 'a, C: ComponentKind> View<'t, 'a, C> {
    pub(super) fn new(component: &'t Component<'a>) -> Self {
        Self {
            component,
            kind: PhantomData,
        }
    }

    /// The underlying component.
    pub fn component(self) -> &'t Component<'a> {
        self.component
    }

    /// Reads a property which occurs at most once. If it is nevertheless repeated, the first
    /// occurrence is used.
    #[allow(clippy::type_complexity)]
    pub fn get<P: OnceIn<C>>(self) -> Result<Option<Reading<'t, 'a, ValueOf<'t, P>>>, ReadError> {
        self.occurrences::<P>()
            .next()
            .map(|property| read::<P, _>(property, P::Codec::read))
            .transpose()
    }

    /// Like [`get`](Self::get), but if a value is invalid only because it is imprecise, returns it
    /// as a type which exposes the imprecision.
    ///
    /// In particular, this reads timestamps such as `DTSTAMP` which are not marked as UTC.
    #[allow(clippy::type_complexity)]
    pub fn get_lenient<P: OnceIn<C, Codec: LenientCodec>>(
        self,
    ) -> Result<Option<Reading<'t, 'a, LenientOf<'t, P>>>, ReadError> {
        self.occurrences::<P>()
            .next()
            .map(|property| read::<P, _>(property, P::Codec::read_lenient))
            .transpose()
    }

    /// Reads every occurrence of a property. Each may fail independently of the others.
    pub fn get_all<P: ManyIn<C>>(
        self,
    ) -> impl Iterator<Item = Result<Reading<'t, 'a, ValueOf<'t, P>>, ReadError>> {
        self.occurrences::<P>()
            .map(|property| read::<P, _>(property, P::Codec::read))
    }

    /// Iterates over the subcomponents of kind `D`.
    pub fn children<D: ChildOf<C>>(self) -> impl Iterator<Item = View<'t, 'a, D>> {
        self.component.components.iter().filter_map(Component::view)
    }

    /// Checks that every property which `calico` defines can be read, and that those which are
    /// required are present, in this component and all of its subcomponents.
    ///
    /// If so, the result can be read without the possibility of failure. Otherwise, returns the
    /// violations responsible. Violations which do not impede reading are disregarded, and can be
    /// found with [`Component::validate`].
    ///
    /// ```
    /// use calico::{Document, component::Event, property::{DtStart, Uid}};
    ///
    /// let source = b"BEGIN:VEVENT\nUID:1\nDTSTAMP:20260101T000000Z\nEND:VEVENT\n";
    /// let document = Document::parse(source)?;
    /// let event = document.components[0].view::<Event>().unwrap().check().unwrap();
    ///
    /// assert_eq!(event.require::<Uid>().value.as_str(), "1");
    /// assert_eq!(event.get::<DtStart>(), None);
    /// # Ok::<(), calico::StructureError>(())
    /// ```
    pub fn check(self) -> Result<CheckedView<'t, 'a, C>, Vec<Violation>> {
        let mut violations = self.component.validate();
        violations.retain(|violation| violation.kind.impedes_reading());
        match violations.is_empty() {
            true => Ok(CheckedView(self)),
            false => Err(violations),
        }
    }

    pub(crate) fn occurrences<P: PropertyKind>(self) -> impl Iterator<Item = &'t Property<'a>> {
        let properties = self.component.properties.iter();
        properties.filter(|property| property.is_named(P::NAME))
    }
}

/// Typed access to a component whose properties are all known to be readable.
///
/// This is obtained from [`View::check`].
#[derive(Debug)]
pub struct CheckedView<'t, 'a, C>(
    // INVARIANT: validating the component yields no violations which impede reading
    View<'t, 'a, C>,
);

impl<C> Clone for CheckedView<'_, '_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<C> Copy for CheckedView<'_, '_, C> {}

const CHECKED: &str = "the component has been checked";

impl<'t, 'a, C: ComponentKind> CheckedView<'t, 'a, C> {
    /// The underlying view, for access to properties which are not covered by the check.
    pub fn view(self) -> View<'t, 'a, C> {
        self.0
    }

    /// Reads a property which is always present.
    pub fn require<P: RequiredIn<C>>(self) -> Reading<'t, 'a, ValueOf<'t, P>> {
        self.get::<P>().expect(CHECKED)
    }

    /// Like [`View::get`], but cannot fail.
    pub fn get<P: OnceIn<C> + CheckedIn<C>>(self) -> Option<Reading<'t, 'a, ValueOf<'t, P>>> {
        self.0.get::<P>().expect(CHECKED)
    }

    /// Like [`View::get_all`], but cannot fail.
    pub fn get_all<P: ManyIn<C> + CheckedIn<C>>(
        self,
    ) -> impl Iterator<Item = Reading<'t, 'a, ValueOf<'t, P>>> {
        self.0.get_all::<P>().map(|reading| reading.expect(CHECKED))
    }

    /// Iterates over the subcomponents of kind `D`, which have been checked too.
    pub fn children<D: ChildOf<C>>(self) -> impl Iterator<Item = CheckedView<'t, 'a, D>> {
        self.0.children().map(CheckedView)
    }
}

/// Typed mutable access to a component of kind `C`.
#[derive(Debug)]
pub struct ViewMut<'t, 'a, C> {
    component: &'t mut Component<'a>,
    kind: PhantomData<C>,
}

impl<'t, 'a, C: ComponentKind> ViewMut<'t, 'a, C> {
    pub(super) fn new(component: &'t mut Component<'a>) -> Self {
        Self {
            component,
            kind: PhantomData,
        }
    }

    /// Reborrows as an immutable view.
    pub fn as_view(&self) -> View<'_, 'a, C> {
        View::new(self.component)
    }

    /// Sets a property which occurs at most once, returning it so that parameters can be added.
    ///
    /// Any previous occurrences are removed along with their parameters, including `TZID`. The new
    /// property takes the position of the first. To keep the parameters, use
    /// [`update`](Self::update).
    pub fn set<P: OnceIn<C>>(&mut self, value: &ValueOf<'_, P>) -> &mut Property<'a> {
        let properties = &mut self.component.properties;
        let index = properties
            .iter()
            .position(|property| property.is_named(P::NAME))
            .unwrap_or(properties.len());
        properties.retain(|property| !property.is_named(P::NAME));
        properties.insert(index, codec::write::<P>(value));
        &mut properties[index]
    }

    /// Modifies the value of a property, returning the property unless it is absent. If it is
    /// repeated, only the first occurrence is modified.
    ///
    /// Unlike with [`set`](Self::set), its parameters are kept, other than those which contradict the
    /// new value. For example, `VALUE` is corrected if a time becomes a date, and `TZID` is removed.
    /// If the value remains the same, then nothing is changed at all.
    ///
    /// ```
    /// use calico::{Document, component::Event, property::DtStart, value::DateTimeOrDate};
    ///
    /// let source = b"BEGIN:VEVENT\r\nDTSTART;TZID=Zurich:20260105T120000\r\nEND:VEVENT\r\n";
    /// let mut document = Document::parse(source)?;
    /// let mut event = document.components[0].view_mut::<Event>().unwrap();
    /// event.update::<DtStart>(|start| {
    ///     if let DateTimeOrDate::DateTime(time) = start {
    ///         *time = time.add_seconds(30 * 60);
    ///     }
    /// })?;
    ///
    /// let output = String::from_utf8(document.to_bytes())?;
    /// assert!(output.contains("DTSTART;TZID=Zurich:20260105T123000\r\n"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn update<P: OnceIn<C>>(
        &mut self,
        update: impl FnOnce(&mut ValueOf<'_, P>),
    ) -> Result<Option<&mut Property<'a>>, ReadError> {
        let mut properties = self.component.properties.iter_mut();
        let Some(property) = properties.find(|property| property.is_named(P::NAME)) else {
            return Ok(None);
        };
        match property.update::<P::Codec>(P::EXPLICIT_VALUE_TYPE, update) {
            Ok(()) => Ok(Some(property)),
            Err(kind) => Err(ReadError::new(P::NAME, property, kind)),
        }
    }

    /// Appends an occurrence of a property, returning it so that parameters can be added.
    pub fn push<P: ManyIn<C>>(&mut self, value: &ValueOf<'_, P>) -> &mut Property<'a> {
        let properties = &mut self.component.properties;
        properties.push(codec::write::<P>(value));
        properties.last_mut().expect("a property was just pushed")
    }

    /// Removes every occurrence of a property.
    pub fn remove<P: PropertyKind>(&mut self) {
        self.component
            .properties
            .retain(|property| !property.is_named(P::NAME));
    }
}
