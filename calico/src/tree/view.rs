//! Typed access to components.

use std::marker::PhantomData;

use super::{
    Component, Property, ReadError,
    codec::{self, Codec, LenientCodec},
    component::{ChildOf, ComponentKind},
    property::{ManyIn, OnceIn, PropertyKind},
};

type ValueOf<'t, P> = <<P as PropertyKind>::Codec as Codec>::Value<'t>;
type LenientOf<'t, P> = <<P as PropertyKind>::Codec as LenientCodec>::Lenient<'t>;

/// A value together with the property it was read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reading<'t, 'a, T> {
    pub value: T,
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

fn read<'t, 'a, P: PropertyKind>(
    property: &'t Property<'a>,
) -> Result<Reading<'t, 'a, ValueOf<'t, P>>, ReadError> {
    let value = codec::read::<P::Codec>(P::NAME, property)?;
    Ok(Reading { value, property })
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
        self.occurrences::<P>().next().map(read::<P>).transpose()
    }

    /// Like [`get`](Self::get), but if a value is invalid only because it is imprecise, returns it
    /// as a type which exposes the imprecision.
    ///
    /// In particular, this reads timestamps such as `DTSTAMP` which are not marked as UTC.
    #[allow(clippy::type_complexity)]
    pub fn get_lenient<P: OnceIn<C, Codec: LenientCodec>>(
        self,
    ) -> Result<Option<Reading<'t, 'a, LenientOf<'t, P>>>, ReadError> {
        let property = self.occurrences::<P>().next();
        property
            .map(|property| {
                let value = codec::read_lenient::<P::Codec>(P::NAME, property)?;
                Ok(Reading { value, property })
            })
            .transpose()
    }

    /// Reads every occurrence of a property. Each may fail independently of the others.
    pub fn get_all<P: ManyIn<C>>(
        self,
    ) -> impl Iterator<Item = Result<Reading<'t, 'a, ValueOf<'t, P>>, ReadError>> {
        self.occurrences::<P>().map(read::<P>)
    }

    /// Iterates over the subcomponents of kind `D`.
    pub fn children<D: ChildOf<C>>(self) -> impl Iterator<Item = View<'t, 'a, D>> {
        self.component.components.iter().filter_map(Component::view)
    }

    fn occurrences<P: PropertyKind>(self) -> impl Iterator<Item = &'t Property<'a>> {
        let properties = self.component.properties.iter();
        properties.filter(|property| property.is_named(P::NAME))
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
    /// Any previous occurrences are removed along with their parameters. The new property takes
    /// the position of the first.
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
