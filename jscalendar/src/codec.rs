//! Conversions between JSON and typed values.

use std::{fmt::Display, marker::PhantomData, str::FromStr};

use calendar_types::{rrule::RRule, set::Token as SharedToken};
use serde_json::{Map, Value};

use crate::{
    error::{ReadError, ReadErrorKind},
    object::{self, MapKey, Object, ObjectKind, ObjectMap},
    patch::PatchObject,
    rule, text,
    value::{
        Color, DateTime, Duration, EmailAddress, GeoUri, Id, LanguageTag, Local, MediaType, Method,
        Percent, Priority, SignedDuration, Token, Uid, Uri, Utc, UtcOffset, Version,
    },
};

/// Returns a description of the JSON type of a value.
pub(crate) fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

fn wrong_type(expected: &'static str, value: &Value) -> ReadError {
    let actual = type_name(value);
    ReadError::new(ReadErrorKind::WrongType { expected, actual })
}

pub(crate) fn read_str(value: &Value) -> Result<&str, ReadError> {
    value.as_str().ok_or_else(|| wrong_type("a string", value))
}

pub(crate) fn read_array(value: &Value) -> Result<&Vec<Value>, ReadError> {
    value
        .as_array()
        .ok_or_else(|| wrong_type("an array", value))
}

pub(crate) fn read_map(value: &Value) -> Result<&Map<String, Value>, ReadError> {
    value
        .as_object()
        .ok_or_else(|| wrong_type("an object", value))
}

/// Reads an integer in the range which can be represented exactly by a floating-point number
/// (§1.5.2). JSON does not distinguish integers such as `1` from numbers such as `1.0`.
pub(crate) fn read_int(value: &Value) -> Result<i64, ReadError> {
    const MAX: i64 = (1 << 53) - 1;

    let Value::Number(number) = value else {
        return Err(wrong_type("a number", value));
    };
    let float = number.as_f64().filter(|float| float.fract() == 0.0);
    let int = number.as_i64().or(float.map(|float| float as i64));
    let int = int.filter(|int| (-MAX..=MAX).contains(int));
    int.ok_or_else(|| ReadError::invalid("an integer"))
}

pub(crate) fn read_unsigned(value: &Value) -> Result<u64, ReadError> {
    let int = read_int(value)?;
    int.try_into()
        .map_err(|_| ReadError::invalid("a non-negative integer"))
}

/// Something which contains objects.
pub(crate) type Visitor<'v, 't> = &'v mut dyn FnMut(&str, &'static str, &'t Map<String, Value>);

/// A conversion between JSON and a typed value.
///
/// This trait is implemented by the codecs in [`property`](crate::property), and cannot be
/// implemented outside of this crate.
pub trait Codec: sealed::Sealed {
    /// The typed value, which may borrow from the object.
    type Value<'t>;

    #[doc(hidden)]
    fn read(value: &Value) -> Result<Self::Value<'_>, ReadError>;

    #[doc(hidden)]
    fn write(value: Self::Value<'_>) -> Value;

    /// Returns `true` iff a value which can be read conforms to the given version.
    #[doc(hidden)]
    fn is_strict(_value: &Value, _version: Version) -> bool {
        true
    }

    /// Visits every object in a value which can be read, with its path and type.
    #[doc(hidden)]
    fn visit<'t>(_value: &'t Value, _visit: Visitor<'_, 't>) {}
}

/// A codec whose value contains objects, which can be modified in place.
pub trait Nested: Codec {
    /// The type of the value.
    type Target: ?Sized;

    #[doc(hidden)]
    fn read_mut(value: &mut Value) -> Result<&mut Self::Target, ReadError>;

    #[doc(hidden)]
    fn empty() -> Value;
}

/// A format for text with a typed value.
///
/// This trait cannot be implemented outside of this crate.
pub trait TextFormat: sealed::Sealed {
    /// The typed value, which may borrow from the text.
    type Value<'t>;

    /// A description of valid values.
    #[doc(hidden)]
    const EXPECTED: &'static str;

    #[doc(hidden)]
    fn decode(text: &str) -> Option<Self::Value<'_>>;

    #[doc(hidden)]
    fn encode(value: Self::Value<'_>) -> String;

    #[doc(hidden)]
    fn is_strict(_text: &str, _version: Version) -> bool {
        true
    }
}

mod sealed {
    pub trait Sealed {}
}

// ============================================================================
// Text
// ============================================================================

macro_rules! borrowed_formats {
    ($($name:ident: $expected:expr, $decode:expr;)+) => {$(
        impl sealed::Sealed for $name {}
        impl TextFormat for $name {
            type Value<'t> = &'t Self;

            const EXPECTED: &'static str = $expected;

            fn decode(text: &str) -> Option<&Self> {
                let decode: fn(&str) -> Option<&Self> = $decode;
                decode(text)
            }

            fn encode(value: &Self) -> String {
                value.as_str().to_owned()
            }
        }
    )+};
}

impl sealed::Sealed for str {}
impl TextFormat for str {
    type Value<'t> = &'t str;

    const EXPECTED: &'static str = "text";

    fn decode(text: &str) -> Option<&str> {
        Some(text)
    }

    fn encode(value: &str) -> String {
        value.to_owned()
    }
}

borrowed_formats! {
    Uid: "text which is not empty", |text| Uid::new(text).ok();
    Uri: "a URI", |text| Uri::new(text).ok();
    Id: Id::EXPECTED, |text| Id::new(text).ok();
    EmailAddress: EmailAddress::EXPECTED, |text| EmailAddress::new(text).ok();
    MediaType: MediaType::EXPECTED, |text| MediaType::new(text).ok();
    GeoUri: GeoUri::EXPECTED, |text| GeoUri::new(text).ok();
}

macro_rules! owned_formats {
    ($($name:ty: $expected:literal, $decode:expr $(, is_strict: $is_strict:expr)?;)+) => {$(
        impl sealed::Sealed for $name {}
        impl TextFormat for $name {
            type Value<'t> = Self;

            const EXPECTED: &'static str = $expected;

            fn decode(text: &str) -> Option<Self> {
                let decode: fn(&str) -> Option<Self> = $decode;
                decode(text)
            }

            fn encode(value: Self) -> String {
                value.to_string()
            }

            $(fn is_strict(text: &str, version: Version) -> bool {
                let is_strict: fn(&str, Version) -> bool = $is_strict;
                is_strict(text, version)
            })?
        }
    )+};
}

/// Fractions of a second are only permitted in version 1.0.
fn has_no_fraction(text: &str, version: Version) -> bool {
    version < Version::V2 || !text.contains('.')
}

owned_formats! {
    DateTime<Local>: "a date and time such as \"2026-01-31T12:00:00\"",
        |text| text::date_time(text, "", Local), is_strict: has_no_fraction;
    DateTime<Utc>: "a date and time in UTC such as \"2026-01-31T12:00:00Z\"",
        |text| text::date_time(text, "Z", Utc), is_strict: has_no_fraction;
    Duration: "a duration such as \"P1DT12H\"", text::duration, is_strict: has_no_fraction;
    SignedDuration: "a duration such as \"-PT15M\"",
        text::signed_duration, is_strict: has_no_fraction;
    LanguageTag: "a language tag", |text| LanguageTag::parse(text).ok();
    Color: "the name of a color, or its components such as \"#ff8000\"", |text| text.parse().ok(),
        is_strict: |text, version| version < Version::V2 || !text.starts_with('#') || text.len() == 7;
}

impl sealed::Sealed for Version {}
impl TextFormat for Version {
    type Value<'t> = Self;

    const EXPECTED: &'static str = "a version such as \"2.0\"";

    fn decode(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        let number = |text: &str| match text.bytes().all(|b| b.is_ascii_digit()) {
            true => text.parse().ok(),
            false => None,
        };
        Some(Self {
            major: number(major)?,
            minor: number(minor)?,
        })
    }

    fn encode(value: Self) -> String {
        value.to_string()
    }
}

impl sealed::Sealed for UtcOffset {}
impl TextFormat for UtcOffset {
    type Value<'t> = Self;

    const EXPECTED: &'static str = "an offset such as \"+01:00\"";

    fn decode(text: &str) -> Option<Self> {
        text::utc_offset(text)
    }

    fn encode(value: Self) -> String {
        let seconds = value.to_seconds();
        let sign = if seconds < 0 { '-' } else { '+' };
        let seconds = seconds.abs();
        let (hour, minute, second) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
        match second {
            0 => format!("{sign}{hour:02}:{minute:02}"),
            _ => format!("{sign}{hour:02}:{minute:02}:{second:02}"),
        }
    }
}

/// Values are case-sensitive (§1.7.1), but are read regardless of their case.
impl<T> sealed::Sealed for SharedToken<T, Box<str>> {}
impl<T: FromStr + Display> TextFormat for SharedToken<T, Box<str>> {
    type Value<'t> = Self;

    const EXPECTED: &'static str = "text";

    fn decode(text: &str) -> Option<Self> {
        text.parse().ok()
    }

    fn encode(value: Self) -> String {
        value.to_string()
    }

    fn is_strict(text: &str, _: Version) -> bool {
        match text.parse::<T>() {
            Ok(known) => known.to_string() == text,
            Err(_) => true,
        }
    }
}

/// The method of a scheduling message, which is written in lowercase.
#[derive(Debug, Clone, Copy)]
pub enum LowercaseMethod {}

impl sealed::Sealed for LowercaseMethod {}
impl TextFormat for LowercaseMethod {
    type Value<'t> = Token<Method>;

    const EXPECTED: &'static str = "text";

    fn decode(text: &str) -> Option<Token<Method>> {
        text.parse().ok()
    }

    fn encode(value: Token<Method>) -> String {
        value.to_string().to_ascii_lowercase()
    }

    fn is_strict(text: &str, _: Version) -> bool {
        !text.bytes().any(|b| b.is_ascii_uppercase())
    }
}

fn decode<T: TextFormat + ?Sized>(text: &str) -> Result<T::Value<'_>, ReadError> {
    T::decode(text).ok_or_else(|| ReadError::invalid(T::EXPECTED))
}

/// A string in the format `T`.
#[derive(Debug, Clone, Copy)]
pub struct Text<T: ?Sized>(PhantomData<T>);

impl<T: ?Sized> sealed::Sealed for Text<T> {}
impl<T: TextFormat + ?Sized> Codec for Text<T> {
    type Value<'t> = T::Value<'t>;

    fn read(value: &Value) -> Result<T::Value<'_>, ReadError> {
        decode::<T>(read_str(value)?)
    }

    fn write(value: T::Value<'_>) -> Value {
        T::encode(value).into()
    }

    fn is_strict(value: &Value, version: Version) -> bool {
        value
            .as_str()
            .is_some_and(|text| T::is_strict(text, version))
    }
}

/// A set of strings in the format `T`, represented by an object whose values are all `true`.
#[derive(Debug, Clone, Copy)]
pub struct Set<T: ?Sized>(PhantomData<T>);

impl<T: ?Sized> sealed::Sealed for Set<T> {}
impl<T: TextFormat + ?Sized> Codec for Set<T> {
    type Value<'t> = Vec<T::Value<'t>>;

    fn read(value: &Value) -> Result<Vec<T::Value<'_>>, ReadError> {
        let items = read_map(value)?.iter().map(|(key, value)| match value {
            Value::Bool(true) => decode::<T>(key).map_err(|error| error.within(key)),
            _ => Err(ReadError::invalid("true").within(key)),
        });
        items.collect()
    }

    fn write(value: Vec<T::Value<'_>>) -> Value {
        let items = value.into_iter().map(|item| (T::encode(item), true.into()));
        Value::Object(items.collect())
    }

    fn is_strict(value: &Value, version: Version) -> bool {
        let mut keys = value.as_object().into_iter().flat_map(Map::keys);
        keys.all(|key| T::is_strict(key, version))
    }
}

/// A reference to a participant. This is a calendar address in version 2.0, and the identifier of a
/// participant in the same object in version 1.0.
#[derive(Debug, Clone, Copy)]
pub enum ParticipantReference {}

impl sealed::Sealed for ParticipantReference {}
impl TextFormat for ParticipantReference {
    type Value<'t> = &'t str;

    const EXPECTED: &'static str = "text";

    fn decode(text: &str) -> Option<&str> {
        Some(text)
    }

    fn encode(value: &str) -> String {
        value.to_owned()
    }

    fn is_strict(text: &str, version: Version) -> bool {
        match version < Version::V2 {
            true => Id::new(text).is_ok(),
            false => Uri::new(text).is_ok(),
        }
    }
}

/// The purposes of an image, of which there can only be one in version 1.0.
#[derive(Debug, Clone, Copy)]
pub enum Purposes {}

type Purpose = Token<crate::value::DisplayPurpose>;

impl sealed::Sealed for Purposes {}
impl Codec for Purposes {
    type Value<'t> = Vec<Purpose>;

    fn read(value: &Value) -> Result<Vec<Purpose>, ReadError> {
        match value {
            Value::String(_) => Text::<Purpose>::read(value).map(|purpose| vec![purpose]),
            _ => Set::<Purpose>::read(value),
        }
    }

    fn write(value: Vec<Purpose>) -> Value {
        Set::<Purpose>::write(value)
    }

    fn is_strict(value: &Value, version: Version) -> bool {
        match value {
            Value::String(text) => version < Version::V2 && Purpose::is_strict(text, version),
            _ => version >= Version::V2 && Set::<Purpose>::is_strict(value, version),
        }
    }
}

/// An object which associates arbitrary names with strings in the format `T`.
#[derive(Debug, Clone, Copy)]
pub struct Table<T: ?Sized>(PhantomData<T>);

impl<T: ?Sized> sealed::Sealed for Table<T> {}
impl<T: TextFormat + ?Sized> Codec for Table<T> {
    type Value<'t> = Vec<(&'t str, T::Value<'t>)>;

    fn read(value: &Value) -> Result<Self::Value<'_>, ReadError> {
        let entries = read_map(value)?.iter().map(|(key, value)| {
            let value = Text::<T>::read(value).map_err(|error| error.within(key))?;
            Ok((key.as_str(), value))
        });
        entries.collect()
    }

    fn write(value: Self::Value<'_>) -> Value {
        let entries = value
            .into_iter()
            .map(|(key, value)| (key.to_owned(), Text::<T>::write(value)));
        Value::Object(entries.collect())
    }
}

/// An array of values which are encoded by `C`.
#[derive(Debug, Clone, Copy)]
pub struct List<C>(PhantomData<C>);

impl<C> sealed::Sealed for List<C> {}
impl<C: Codec> Codec for List<C> {
    type Value<'t> = Vec<C::Value<'t>>;

    fn read(value: &Value) -> Result<Self::Value<'_>, ReadError> {
        let items = read_array(value)?.iter().enumerate();
        items
            .map(|(i, item)| C::read(item).map_err(|error| error.within(&i.to_string())))
            .collect()
    }

    fn write(value: Self::Value<'_>) -> Value {
        Value::Array(value.into_iter().map(C::write).collect())
    }

    fn is_strict(value: &Value, version: Version) -> bool {
        let mut items = value.as_array().into_iter().flatten();
        items.all(|item| C::is_strict(item, version))
    }

    fn visit<'t>(value: &'t Value, visit: Visitor<'_, 't>) {
        for (i, item) in value.as_array().into_iter().flatten().enumerate() {
            C::visit(item, &mut |path, kind, map| {
                visit(&crate::error::join(&i.to_string(), path), kind, map);
            });
        }
    }
}

// ============================================================================
// Booleans and numbers
// ============================================================================

/// A boolean.
#[derive(Debug, Clone, Copy)]
pub enum Boolean {}

impl sealed::Sealed for Boolean {}
impl Codec for Boolean {
    type Value<'t> = bool;

    fn read(value: &Value) -> Result<bool, ReadError> {
        value
            .as_bool()
            .ok_or_else(|| wrong_type("a boolean", value))
    }

    fn write(value: bool) -> Value {
        value.into()
    }
}

/// A non-negative integer, which is at most 2⁵³ - 1.
#[derive(Debug, Clone, Copy)]
pub enum UnsignedInt {}

impl sealed::Sealed for UnsignedInt {}
impl Codec for UnsignedInt {
    type Value<'t> = u64;

    fn read(value: &Value) -> Result<u64, ReadError> {
        read_unsigned(value)
    }

    fn write(value: u64) -> Value {
        value.into()
    }
}

/// An integer with a more specific type.
#[derive(Debug, Clone, Copy)]
pub struct Integer<T>(PhantomData<T>);

impl<T> sealed::Sealed for Integer<T> {}
impl Codec for Integer<Priority> {
    type Value<'t> = Priority;

    fn read(value: &Value) -> Result<Priority, ReadError> {
        use Priority::*;

        const ALL: [Priority; 10] = [Zero, A1, A2, A3, B1, B2, B3, C1, C2, C3];
        let priority = usize::try_from(read_int(value)?).ok();
        let priority = priority.and_then(|priority| ALL.get(priority));
        priority
            .copied()
            .ok_or_else(|| ReadError::invalid("an integer from 0 to 9"))
    }

    fn write(value: Priority) -> Value {
        (value as u8).into()
    }
}

impl Codec for Integer<Percent> {
    type Value<'t> = Percent;

    fn read(value: &Value) -> Result<Percent, ReadError> {
        let percent = u8::try_from(read_int(value)?).ok().and_then(Percent::new);
        percent.ok_or_else(|| ReadError::invalid("an integer from 0 to 100"))
    }

    fn write(value: Percent) -> Value {
        value.get().into()
    }
}

// ============================================================================
// Objects
// ============================================================================

/// Checks the type of an object where it is implied to be `K`.
fn check_kind<K: ObjectKind>(map: &Map<String, Value>) -> Result<(), ReadError> {
    let Some(kind) = map.get("@type") else {
        return Ok(());
    };
    match read_str(kind).map_err(|error| error.within("@type"))? {
        kind if kind == K::NAME => Ok(()),
        kind => Err(ReadError::new(ReadErrorKind::WrongObject {
            expected: K::NAME,
            actual: kind.to_owned(),
        })),
    }
}

/// An object of kind `K`.
#[derive(Debug, Clone, Copy)]
pub struct Single<K>(PhantomData<K>);

impl<K> sealed::Sealed for Single<K> {}
impl<K: ObjectKind> Codec for Single<K> {
    type Value<'t> = &'t Object<K>;

    fn read(value: &Value) -> Result<&Object<K>, ReadError> {
        let map = read_map(value)?;
        check_kind::<K>(map)?;
        Ok(Object::from_map(map))
    }

    fn write(value: &Object<K>) -> Value {
        Value::Object(value.as_map().clone())
    }

    fn visit<'t>(value: &'t Value, visit: Visitor<'_, 't>) {
        if let Value::Object(map) = value {
            visit("", K::NAME, map);
        }
    }
}

/// An object which associates keys with objects of kind `K`.
#[derive(Debug, Clone, Copy)]
pub struct MapOf<K, Key: ?Sized = Id>(PhantomData<(K, PhantomData<Key>)>);

fn check_map<K: ObjectKind, Key: MapKey + ?Sized>(value: &Value) -> Result<(), ReadError> {
    for (key, value) in read_map(value)? {
        let result = decode::<Key>(key).and_then(|_| Single::<K>::read(value));
        result.map_err(|error| error.within(key))?;
    }
    Ok(())
}

impl<K, Key: ?Sized> sealed::Sealed for MapOf<K, Key> {}
impl<K: ObjectKind, Key: MapKey + ?Sized> Codec for MapOf<K, Key> {
    type Value<'t> = &'t ObjectMap<K, Key>;

    fn read(value: &Value) -> Result<&ObjectMap<K, Key>, ReadError> {
        check_map::<K, Key>(value)?;
        read_map(value).map(ObjectMap::from_map)
    }

    fn write(value: &ObjectMap<K, Key>) -> Value {
        Value::Object(value.as_map().clone())
    }

    fn visit<'t>(value: &'t Value, visit: Visitor<'_, 't>) {
        for (key, value) in value.as_object().into_iter().flatten() {
            if let Value::Object(map) = value {
                visit(key, K::NAME, map);
            }
        }
    }
}

impl<K: ObjectKind, Key: MapKey + ?Sized> Nested for MapOf<K, Key> {
    type Target = ObjectMap<K, Key>;

    fn read_mut(value: &mut Value) -> Result<&mut ObjectMap<K, Key>, ReadError> {
        check_map::<K, Key>(value)?;
        match value {
            Value::Object(map) => Ok(ObjectMap::from_map_mut(map)),
            _ => Err(wrong_type("an object", value)),
        }
    }

    fn empty() -> Value {
        Value::Object(Map::new())
    }
}

/// An entry of a group.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum Entry<'t> {
    /// An event.
    Event(&'t Object<object::Event>),
    /// A task, which can only occur in version 1.0.
    Task(&'t Object<object::v1::Task>),
    /// An object of some other type, which should be ignored but preserved.
    Unknown(&'t Map<String, Value>),
}

/// The entries of a group.
#[derive(Debug, Clone, Copy)]
pub enum Entries {}

impl sealed::Sealed for Entries {}
impl Codec for Entries {
    type Value<'t> = Entry<'t>;

    fn read(value: &Value) -> Result<Entry<'_>, ReadError> {
        let map = read_map(value)?;
        let kind = map
            .get("@type")
            .ok_or_else(|| ReadError::missing("@type"))?;
        let kind = read_str(kind).map_err(|error| error.within("@type"))?;
        Ok(match kind {
            object::Event::NAME => Entry::Event(Object::from_map(map)),
            object::v1::Task::NAME => Entry::Task(Object::from_map(map)),
            _ => Entry::Unknown(map),
        })
    }

    fn write(value: Entry<'_>) -> Value {
        let map = match value {
            Entry::Event(event) => event.as_map(),
            Entry::Task(task) => task.as_map(),
            Entry::Unknown(map) => map,
        };
        Value::Object(map.clone())
    }

    fn visit<'t>(value: &'t Value, visit: Visitor<'_, 't>) {
        match Self::read(value) {
            Ok(Entry::Event(event)) => visit("", object::Event::NAME, event.as_map()),
            Ok(Entry::Task(task)) => visit("", object::v1::Task::NAME, task.as_map()),
            _ => {}
        }
    }
}

/// The trigger of an alert.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum AnyTrigger<'t> {
    /// A trigger relative to the start or end of an object.
    Offset(&'t Object<object::OffsetTrigger>),
    /// A trigger at a particular time.
    Absolute(&'t Object<object::AbsoluteTrigger>),
    /// A trigger of some other type, which should be ignored but preserved.
    Unknown(&'t Map<String, Value>),
}

/// The trigger of an alert, whose type may be omitted if it is an
/// [`OffsetTrigger`](object::OffsetTrigger).
#[derive(Debug, Clone, Copy)]
pub enum Triggers {}

impl sealed::Sealed for Triggers {}
impl Codec for Triggers {
    type Value<'t> = AnyTrigger<'t>;

    fn read(value: &Value) -> Result<AnyTrigger<'_>, ReadError> {
        let map = read_map(value)?;
        let kind = map.get("@type").map(read_str).transpose();
        Ok(match kind.map_err(|error| error.within("@type"))? {
            None | Some(object::OffsetTrigger::NAME) => AnyTrigger::Offset(Object::from_map(map)),
            Some(object::AbsoluteTrigger::NAME) => AnyTrigger::Absolute(Object::from_map(map)),
            Some(_) => AnyTrigger::Unknown(map),
        })
    }

    fn write(value: AnyTrigger<'_>) -> Value {
        let map = match value {
            AnyTrigger::Offset(trigger) => trigger.as_map(),
            AnyTrigger::Absolute(trigger) => trigger.as_map(),
            AnyTrigger::Unknown(map) => map,
        };
        Value::Object(map.clone())
    }

    fn visit<'t>(value: &'t Value, visit: Visitor<'_, 't>) {
        match Self::read(value) {
            Ok(AnyTrigger::Offset(trigger)) => {
                visit("", object::OffsetTrigger::NAME, trigger.as_map());
            }
            Ok(AnyTrigger::Absolute(trigger)) => {
                visit("", object::AbsoluteTrigger::NAME, trigger.as_map());
            }
            _ => {}
        }
    }
}

// ============================================================================
// Rules and patches
// ============================================================================

/// A recurrence rule.
#[derive(Debug, Clone, Copy)]
pub enum Rule {}

impl sealed::Sealed for Rule {}
impl Codec for Rule {
    type Value<'t> = RRule;

    fn read(value: &Value) -> Result<RRule, ReadError> {
        rule::read(value)
    }

    fn write(value: RRule) -> Value {
        rule::write(&value)
    }

    fn is_strict(value: &Value, version: Version) -> bool {
        rule::is_strict(value, version)
    }
}

/// An object which associates keys in the format `T` with patches.
#[derive(Debug, Clone, Copy)]
pub struct Patches<T: ?Sized>(PhantomData<T>);

impl<T: ?Sized> sealed::Sealed for Patches<T> {}
impl<T: TextFormat + ?Sized> Codec for Patches<T> {
    type Value<'t> = Vec<(T::Value<'t>, &'t PatchObject)>;

    fn read(value: &Value) -> Result<Self::Value<'_>, ReadError> {
        let entries = read_map(value)?.iter().map(|(key, value)| {
            let entry = decode::<T>(key).and_then(|decoded| {
                let patch = PatchObject::from_map(read_map(value)?);
                Ok((decoded, patch))
            });
            entry.map_err(|error| error.within(key))
        });
        entries.collect()
    }

    fn write(value: Self::Value<'_>) -> Value {
        let entries = value.into_iter().map(|(key, patch)| {
            let patch = Value::Object(patch.as_map().clone());
            (T::encode(key), patch)
        });
        Value::Object(entries.collect())
    }

    fn is_strict(value: &Value, version: Version) -> bool {
        let mut keys = value.as_object().into_iter().flat_map(Map::keys);
        keys.all(|key| T::is_strict(key, version))
    }
}
