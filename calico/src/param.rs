//! Kinds of property parameter.
//!
//! As with [properties](crate::property), each parameter is described once by its name and
//! [codec](ParamCodec), and further parameters can be described outside of this crate:
//!
//! ```
//! use calico::param::{ParamKind, Text};
//!
//! enum Filename {}
//!
//! impl ParamKind for Filename {
//!     const NAME: &'static str = "FILENAME";
//!     type Codec = Text;
//! }
//! ```
//!
//! `VALUE` and `ENCODING` are deliberately absent. They are determined by the value of the
//! property, so they are written along with it and must not be changed independently.

use std::{borrow::Cow, fmt, marker::PhantomData, str::FromStr};

use crate::{
    error::ReadErrorKind,
    line::Param,
    value::{
        CalendarUserType, DisplayType, FeatureType, FormatType, FormatTypeBuf, FreeBusyType,
        LanguageTag, Name, ParticipationRole, ParticipationStatus, PositiveInteger,
        RelationshipType, ThisAndFuture, Token, TriggerRelation, Uri,
    },
};

/// A parameter with a statically known name and type.
pub trait ParamKind {
    /// The name of the parameter.
    const NAME: &'static str;
    /// The codec for its value.
    type Codec: ParamCodec;
}

/// A conversion between the wire format of a parameter and a typed value.
///
/// This trait is implemented by [`List`] and every [`ItemCodec`], and cannot be implemented
/// outside of this crate.
pub trait ParamCodec {
    /// The typed value, which may borrow from the parameter.
    type Value<'t>;

    #[doc(hidden)]
    const IS_LIST: bool;

    #[doc(hidden)]
    fn read(param: Param<'_>) -> Result<Self::Value<'_>, ReadErrorKind>;

    #[doc(hidden)]
    fn write<'v>(value: &'v Self::Value<'_>) -> Vec<Cow<'v, str>>;
}

/// A codec for a parameter with a single value, or for one item of a [`List`].
pub trait ItemCodec: sealed::Sealed {
    /// The typed value, which may borrow from the parameter.
    type Value<'t>;

    #[doc(hidden)]
    fn decode(text: Cow<'_, str>) -> Option<Self::Value<'_>>;

    #[doc(hidden)]
    fn encode<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str>;
}

mod sealed {
    pub trait Sealed {}
}

const SYNTAX_ERROR: ReadErrorKind = ReadErrorKind::Syntax { offset: 0 };

impl<C: ItemCodec> ParamCodec for C {
    type Value<'t> = C::Value<'t>;

    const IS_LIST: bool = false;

    fn read(param: Param<'_>) -> Result<Self::Value<'_>, ReadErrorKind> {
        C::decode(param.text()?).ok_or(SYNTAX_ERROR)
    }

    fn write<'v>(value: &'v Self::Value<'_>) -> Vec<Cow<'v, str>> {
        vec![C::encode(value)]
    }
}

/// A comma-separated list.
#[derive(Debug, Clone, Copy)]
pub struct List<C>(PhantomData<C>);

impl<C: ItemCodec> ParamCodec for List<C> {
    type Value<'t> = Vec<C::Value<'t>>;

    const IS_LIST: bool = true;

    fn read(param: Param<'_>) -> Result<Self::Value<'_>, ReadErrorKind> {
        param
            .values()
            .map(|item| C::decode(item?).ok_or(SYNTAX_ERROR))
            .collect()
    }

    fn write<'v>(value: &'v Self::Value<'_>) -> Vec<Cow<'v, str>> {
        value.iter().map(|item| C::encode(item)).collect()
    }
}

/// Arbitrary text.
#[derive(Debug, Clone, Copy)]
pub enum Text {}

impl sealed::Sealed for Text {}
impl ItemCodec for Text {
    type Value<'t> = Cow<'t, str>;

    fn decode(text: Cow<'_, str>) -> Option<Self::Value<'_>> {
        Some(text)
    }

    fn encode<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str> {
        Cow::Borrowed(value)
    }
}

/// A URI or calendar user address.
#[derive(Debug, Clone, Copy)]
pub enum UriRef {}

impl sealed::Sealed for UriRef {}
impl ItemCodec for UriRef {
    type Value<'t> = Cow<'t, Uri>;

    fn decode(text: Cow<'_, str>) -> Option<Self::Value<'_>> {
        Some(Uri::from_cow(text))
    }

    fn encode<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str> {
        value.as_str().into()
    }
}

/// One of a set of tokens which may be extended by other standards or vendors.
#[derive(Debug, Clone, Copy)]
pub struct Extensible<T>(PhantomData<T>);

impl<T> sealed::Sealed for Extensible<T> {}
impl<T: FromStr + fmt::Display> ItemCodec for Extensible<T> {
    type Value<'t> = Token<T, Box<Name>>;

    fn decode(text: Cow<'_, str>) -> Option<Self::Value<'_>> {
        match text.parse() {
            Ok(known) => Some(Token::Known(known)),
            Err(_) => Some(Token::Unknown(Name::new(&text).ok()?.into())),
        }
    }

    fn encode<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str> {
        match value {
            Token::Known(known) => known.to_string().into(),
            Token::Unknown(name) => name.as_str().into(),
        }
    }
}

/// A type whose only formats are those of its [`FromStr`] and [`Display`](fmt::Display) implementations.
#[derive(Debug, Clone, Copy)]
pub struct Exactly<T>(PhantomData<T>);

impl<T> sealed::Sealed for Exactly<T> {}
impl<T: FromStr + fmt::Display> ItemCodec for Exactly<T> {
    type Value<'t> = T;

    fn decode(text: Cow<'_, str>) -> Option<Self::Value<'_>> {
        text.parse().ok()
    }

    fn encode<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str> {
        value.to_string().into()
    }
}

/// `TRUE` or `FALSE`.
#[derive(Debug, Clone, Copy)]
pub enum Boolean {}

impl sealed::Sealed for Boolean {}
impl ItemCodec for Boolean {
    type Value<'t> = bool;

    fn decode(text: Cow<'_, str>) -> Option<bool> {
        match text {
            text if text.eq_ignore_ascii_case("TRUE") => Some(true),
            text if text.eq_ignore_ascii_case("FALSE") => Some(false),
            _ => None,
        }
    }

    fn encode<'v>(value: &'v bool) -> Cow<'v, str> {
        if *value { "TRUE" } else { "FALSE" }.into()
    }
}

/// The value of `RANGE`.
#[derive(Debug, Clone, Copy)]
pub enum RangeValue {}

impl sealed::Sealed for RangeValue {}
impl ItemCodec for RangeValue {
    type Value<'t> = ThisAndFuture;

    fn decode(text: Cow<'_, str>) -> Option<ThisAndFuture> {
        text.eq_ignore_ascii_case("THISANDFUTURE")
            .then_some(ThisAndFuture)
    }

    fn encode<'v>(_: &'v ThisAndFuture) -> Cow<'v, str> {
        "THISANDFUTURE".into()
    }
}

/// A media type.
#[derive(Debug, Clone, Copy)]
pub enum MediaType {}

impl sealed::Sealed for MediaType {}
impl ItemCodec for MediaType {
    type Value<'t> = FormatTypeBuf;

    fn decode(text: Cow<'_, str>) -> Option<FormatTypeBuf> {
        FormatType::new(&text).ok().map(ToOwned::to_owned)
    }

    fn encode<'v>(value: &'v FormatTypeBuf) -> Cow<'v, str> {
        value.as_str().into()
    }
}

macro_rules! params {
    ($($kind:ident = $name:literal as $codec:ty;)+) => {$(
        #[doc = concat!("`", $name, "`")]
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl ParamKind for $kind {
            const NAME: &'static str = $name;
            type Codec = $codec;
        }
    )+

        /// Checks a parameter if it is known, returning whether its value conforms to the grammar.
        pub(crate) fn check(
            param: Param<'_>,
        ) -> Option<(&'static str, Result<bool, ReadErrorKind>)> {
            fn check<C: ParamCodec>(param: Param<'_>) -> Result<bool, ReadErrorKind> {
                C::read(param)?;
                Ok(C::IS_LIST || param.values().count() == 1)
            }

            $(if param.is_named($name) {
                return Some(($name, check::<$codec>(param)));
            })+
            None
        }
    };
}

params! {
    // RFC 5545
    AltRep = "ALTREP" as UriRef;
    CommonName = "CN" as Text;
    CuType = "CUTYPE" as Extensible<CalendarUserType>;
    DelegatedFrom = "DELEGATED-FROM" as List<UriRef>;
    DelegatedTo = "DELEGATED-TO" as List<UriRef>;
    Dir = "DIR" as UriRef;
    FbType = "FBTYPE" as Extensible<FreeBusyType>;
    FmtType = "FMTTYPE" as MediaType;
    Language = "LANGUAGE" as Exactly<LanguageTag>;
    Member = "MEMBER" as List<UriRef>;
    PartStat = "PARTSTAT" as Extensible<ParticipationStatus>;
    Range = "RANGE" as RangeValue;
    Related = "RELATED" as Exactly<TriggerRelation>;
    RelType = "RELTYPE" as Extensible<RelationshipType>;
    Role = "ROLE" as Extensible<ParticipationRole>;
    Rsvp = "RSVP" as Boolean;
    SentBy = "SENT-BY" as UriRef;
    TzId = "TZID" as Text;
    // RFC 7986
    Display = "DISPLAY" as List<Extensible<DisplayType>>;
    Email = "EMAIL" as Text;
    Feature = "FEATURE" as List<Extensible<FeatureType>>;
    Label = "LABEL" as Text;
    // RFC 9073
    Derived = "DERIVED" as Boolean;
    Order = "ORDER" as Exactly<PositiveInteger>;
    Schema = "SCHEMA" as UriRef;
}
