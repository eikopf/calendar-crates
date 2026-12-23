//! JSON objects with a known type.

use std::{collections::HashMap, fmt, marker::PhantomData};

use ref_cast::{RefCastCustom, ref_cast_custom};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::{Map, Value};

use crate::{
    codec::{Codec, Nested, TextFormat, type_name},
    error::{KindError, ParseError, ReadError},
    property::{MandatoryIn, Property, PropertyOf},
    value::{Id, Version},
};

/// A type of object.
///
/// The properties available in an object are given by implementations of [`PropertyOf`].
pub trait ObjectKind: 'static {
    /// The name of the type, i.e. the value of `@type`.
    const NAME: &'static str;
}

macro_rules! kinds {
    ($($(#[$meta:meta])* $kind:ident;)+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl ObjectKind for $kind {
            const NAME: &'static str = stringify!($kind);
        }
    )+};
}

kinds! {
    /// An event (§2.2).
    Event;
    /// A collection of calendar objects (§2.3).
    Group;
    /// A physical location (§3.2.5).
    Location;
    /// A virtual location, such as a video conference (§3.2.7).
    VirtualLocation;
    /// An external resource (§1.5.11).
    Link;
    /// A relationship to another object (§1.5.10).
    Relation;
    /// A participant (§3.4.6).
    Participant;
    /// An alert or reminder (§3.5.1).
    Alert;
    /// A trigger relative to the start or end of an object (§3.5.1).
    OffsetTrigger;
    /// A trigger at a particular time (§3.5.1).
    AbsoluteTrigger;
}

/// Kinds of object which only exist in version 1.0, i.e. RFC 8984.
pub mod v1 {
    use super::ObjectKind;

    kinds! {
        /// A task (RFC 8984 §2.2). This type is reserved for a future extension of version 2.0.
        Task;
        /// The definition of a time zone (RFC 8984 §4.7.2).
        TimeZone;
        /// A part of the definition of a time zone (RFC 8984 §4.7.2).
        TimeZoneRule;
    }
}

pub(crate) type ValueOf<'t, P> = <<P as Property>::Codec as Codec>::Value<'t>;

/// A JSON object of kind `K`, whose properties are only interpreted when they are read.
///
/// Like `str` and `String`, this is used both by reference and by value. The representation is that
/// of a JSON object, so every property is preserved, whether it is known or not.
///
/// ```
/// use jscalendar::{Object, object::Event, property::Title};
///
/// let mut event = Object::<Event>::parse(r#"{"@type": "Event", "title": "Lunch", "x": [1]}"#)?;
/// assert_eq!(event.get::<Title>()?, Some("Lunch"));
///
/// event.set::<Title>("Dinner");
/// assert_eq!(event.to_string(), r#"{"@type":"Event","title":"Dinner","x":[1]}"#);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(RefCastCustom)]
#[repr(transparent)]
pub struct Object<K> {
    map: Map<String, Value>,
    #[trivial]
    kind: PhantomData<fn() -> K>,
}

impl<K> Object<K> {
    #[ref_cast_custom]
    pub(crate) fn from_map(map: &Map<String, Value>) -> &Self;

    #[ref_cast_custom]
    pub(crate) fn from_map_mut(map: &mut Map<String, Value>) -> &mut Self;
}

impl<K> Clone for Object<K> {
    fn clone(&self) -> Self {
        Self {
            map: self.map.clone(),
            kind: PhantomData,
        }
    }
}

impl<K> PartialEq for Object<K> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl<K> Eq for Object<K> {}

impl<K> fmt::Debug for Object<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.map, f)
    }
}

/// Writes the object as JSON.
impl<K> fmt::Display for Object<K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let json = serde_json::to_string(&self.map).map_err(|_| fmt::Error)?;
        f.write_str(&json)
    }
}

impl<K> Serialize for Object<K> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.map.serialize(serializer)
    }
}

impl<'de, K: ObjectKind> Deserialize<'de> for Object<K> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::from_value(Value::deserialize(deserializer)?).map_err(D::Error::custom)
    }
}

impl<K> From<Object<K>> for Value {
    fn from(object: Object<K>) -> Self {
        Self::Object(object.map)
    }
}

impl<K: ObjectKind> Default for Object<K> {
    fn default() -> Self {
        Self::new()
    }
}

fn check_kind<K: ObjectKind>(value: &Value) -> Result<(), KindError> {
    let expected = K::NAME;
    let Value::Object(map) = value else {
        let actual = type_name(value);
        return Err(KindError::NotAnObject { expected, actual });
    };
    match map.get("@type") {
        Some(Value::String(actual)) if actual == expected => Ok(()),
        Some(Value::String(actual)) => Err(KindError::Mismatch {
            expected,
            actual: actual.clone(),
        }),
        _ => Err(KindError::Untyped { expected }),
    }
}

impl<K: ObjectKind> Object<K> {
    /// Creates an object with no properties other than its type.
    pub fn new() -> Self {
        let mut map = Map::new();
        map.insert("@type".to_owned(), K::NAME.into());
        Self {
            map,
            kind: PhantomData,
        }
    }

    /// Parses JSON, which must be an object with the appropriate `@type`.
    ///
    /// The properties of the object are not checked until they are read. To check all of them, use
    /// [`Object::validate`].
    pub fn parse(source: impl AsRef<[u8]>) -> Result<Self, ParseError> {
        Ok(Self::from_value(serde_json::from_slice(source.as_ref())?)?)
    }

    /// Converts a JSON value, which must be an object with the appropriate `@type`.
    pub fn from_value(value: Value) -> Result<Self, KindError> {
        check_kind::<K>(&value)?;
        match value {
            Value::Object(map) => Ok(Self {
                map,
                kind: PhantomData,
            }),
            _ => unreachable!("the value is an object, since it has a kind"),
        }
    }

    /// Like [`from_value`](Self::from_value), but borrows the value.
    pub fn from_value_ref(value: &Value) -> Result<&Self, KindError> {
        check_kind::<K>(value)?;
        match value {
            Value::Object(map) => Ok(Self::from_map(map)),
            _ => unreachable!("the value is an object, since it has a kind"),
        }
    }

    /// Like [`from_value`](Self::from_value), but borrows the value mutably.
    pub fn from_value_mut(value: &mut Value) -> Result<&mut Self, KindError> {
        check_kind::<K>(value)?;
        match value {
            Value::Object(map) => Ok(Self::from_map_mut(map)),
            _ => unreachable!("the value is an object, since it has a kind"),
        }
    }

    /// Reads a property, or returns `None` if it is absent or `null`.
    ///
    /// Many properties have a default value, which is given by the specification.
    pub fn get<P: PropertyOf<K>>(&self) -> Result<Option<ValueOf<'_, P>>, ReadError> {
        match self.map.get(P::NAME) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => match P::Codec::read(value) {
                Ok(value) => Ok(Some(value)),
                Err(error) => Err(error.within(P::NAME)),
            },
        }
    }

    /// Reads a mandatory property, whose absence is an error.
    pub fn require<P: MandatoryIn<K>>(&self) -> Result<ValueOf<'_, P>, ReadError> {
        self.get::<P>()?.ok_or_else(|| ReadError::missing(P::NAME))
    }

    /// Sets a property, replacing any previous value.
    pub fn set<P: PropertyOf<K>>(&mut self, value: ValueOf<'_, P>) {
        self.map.insert(P::NAME.to_owned(), P::Codec::write(value));
    }

    /// Modifies the value of a property, returning `false` if it is absent.
    ///
    /// If this has no effect, then the property is left exactly as it was written.
    pub fn update<P: PropertyOf<K>>(
        &mut self,
        update: impl FnOnce(&mut ValueOf<'_, P>),
    ) -> Result<bool, ReadError> {
        let Some(mut value) = self.get::<P>()? else {
            return Ok(false);
        };
        update(&mut value);
        let updated = P::Codec::write(value);
        let original = self.get::<P>()?.map(P::Codec::write);
        if original.as_ref() != Some(&updated) {
            self.map.insert(P::NAME.to_owned(), updated);
        }
        Ok(true)
    }

    /// Removes a property, returning `true` iff it was present.
    pub fn remove<P: PropertyOf<K>>(&mut self) -> bool {
        self.map.remove(P::NAME).is_some()
    }

    /// Returns mutable access to a property which contains other objects, or `None` if it is absent
    /// or `null`.
    #[allow(clippy::type_complexity)]
    pub fn get_mut<P>(&mut self) -> Result<Option<&mut <P::Codec as Nested>::Target>, ReadError>
    where
        P: PropertyOf<K, Codec: Nested>,
    {
        match self.map.get_mut(P::NAME) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => match P::Codec::read_mut(value) {
                Ok(value) => Ok(Some(value)),
                Err(error) => Err(error.within(P::NAME)),
            },
        }
    }

    /// Returns mutable access to a property which contains other objects, creating it if it is absent
    /// or `null`.
    ///
    /// ```
    /// use jscalendar::{Object, object::{Event, Location}, property::{Locations, Name}, value::Id};
    ///
    /// let mut location = Object::<Location>::new();
    /// location.set::<Name>("Zurich");
    ///
    /// let mut event = Object::<Event>::new();
    /// event.get_or_insert::<Locations>()?.insert(Id::new("a").unwrap(), location);
    /// assert_eq!(event.get::<Locations>()?.unwrap().len(), 1);
    /// # Ok::<(), jscalendar::ReadError>(())
    /// ```
    pub fn get_or_insert<P>(&mut self) -> Result<&mut <P::Codec as Nested>::Target, ReadError>
    where
        P: PropertyOf<K, Codec: Nested>,
    {
        let value = self.map.entry(P::NAME).or_insert(Value::Null);
        if value.is_null() {
            *value = P::Codec::empty();
        }
        P::Codec::read_mut(value).map_err(|error| error.within(P::NAME))
    }

    /// The version of JSCalendar to which the object conforms.
    ///
    /// Objects without a `version` property conform to version 1.0. For the entries of a [`Group`],
    /// it is instead the version of the group which matters.
    pub fn version(&self) -> Result<Version, ReadError>
    where
        crate::property::Version: PropertyOf<K>,
    {
        let version = self.get::<crate::property::Version>()?;
        Ok(version.unwrap_or(Version::V1))
    }
}

impl<K> Object<K> {
    /// The underlying JSON object.
    pub fn as_map(&self) -> &Map<String, Value> {
        &self.map
    }

    /// The underlying JSON object. This is useful for properties with no [`Property`] type.
    pub fn as_map_mut(&mut self) -> &mut Map<String, Value> {
        &mut self.map
    }
}

/// A JSON object in which every value is an object of kind `K`, and every key is a `Key`.
#[derive(RefCastCustom)]
#[repr(transparent)]
pub struct ObjectMap<K, Key: ?Sized = Id> {
    // INVARIANT: every key can be decoded as a `Key`, and every value is an object
    map: Map<String, Value>,
    #[trivial]
    kind: PhantomData<fn(&Key) -> K>,
}

/// A type which can be used as the key of an [`ObjectMap`].
pub trait MapKey: for<'t> TextFormat<Value<'t> = &'t Self> + 'static {
    /// The key as a string.
    fn as_key(&self) -> &str;
}

impl MapKey for str {
    fn as_key(&self) -> &str {
        self
    }
}

impl MapKey for Id {
    fn as_key(&self) -> &str {
        self.as_str()
    }
}

impl<K, Key: MapKey + ?Sized> fmt::Debug for ObjectMap<K, Key> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.map, f)
    }
}

impl<K, Key: MapKey + ?Sized> PartialEq for ObjectMap<K, Key> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl<K: ObjectKind, Key: MapKey + ?Sized> ObjectMap<K, Key> {
    /// The caller must check that the invariant holds.
    #[ref_cast_custom]
    pub(crate) fn from_map(map: &Map<String, Value>) -> &Self;

    /// The caller must check that the invariant holds.
    #[ref_cast_custom]
    pub(crate) fn from_map_mut(map: &mut Map<String, Value>) -> &mut Self;

    pub(crate) fn as_map(&self) -> &Map<String, Value> {
        &self.map
    }

    /// Returns the object with the given key.
    pub fn get(&self, key: &Key) -> Option<&Object<K>> {
        let value = self.map.get(key.as_key())?;
        value.as_object().map(Object::from_map)
    }

    /// Returns the object with the given key.
    pub fn get_mut(&mut self, key: &Key) -> Option<&mut Object<K>> {
        let value = self.map.get_mut(key.as_key())?;
        value.as_object_mut().map(Object::from_map_mut)
    }

    /// Inserts an object, returning any which it replaces.
    pub fn insert(&mut self, key: &Key, object: Object<K>) -> Option<Object<K>> {
        let old = self.map.insert(key.as_key().to_owned(), object.into());
        Self::from_old(old)
    }

    /// Removes an object.
    pub fn remove(&mut self, key: &Key) -> Option<Object<K>> {
        Self::from_old(self.map.remove(key.as_key()))
    }

    fn from_old(value: Option<Value>) -> Option<Object<K>> {
        match value {
            Some(Value::Object(map)) => Some(Object {
                map,
                kind: PhantomData,
            }),
            _ => None,
        }
    }

    /// Iterates over the objects and their keys.
    pub fn iter(&self) -> impl Iterator<Item = (&Key, &Object<K>)> {
        self.map.iter().filter_map(|(key, value)| {
            let object = Object::from_map(value.as_object()?);
            Some((Key::decode(key)?, object))
        })
    }

    /// Iterates over the objects.
    pub fn values(&self) -> impl Iterator<Item = &Object<K>> {
        self.iter().map(|(_, object)| object)
    }

    /// The number of objects.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Returns `true` iff there are no objects.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

impl<K: ObjectKind> Object<K> {
    /// Evaluates the time zones which are defined by the object, by their identifiers. Definitions
    /// which cannot be evaluated are omitted.
    ///
    /// These only exist in version 1.0. In version 2.0, every identifier is that of a time zone in
    /// the IANA time zone database.
    pub fn time_zones(&self) -> HashMap<String, calendar_types::zone::CustomTimeZone>
    where
        crate::property::v1::TimeZones: PropertyOf<K>,
    {
        let zones = self.get::<crate::property::v1::TimeZones>().ok().flatten();
        let zones = zones.into_iter().flat_map(ObjectMap::iter);
        zones
            .filter_map(|(id, zone)| Some((id.to_owned(), zone.evaluate().ok()?)))
            .collect()
    }
}
