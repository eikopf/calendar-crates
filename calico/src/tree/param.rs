//! Kinds of property parameter.

use std::borrow::Cow;

use crate::model::{
    primitive::{ParticipationRole, ParticipationStatus, Token},
    string::Name,
};

/// A single-valued parameter with a statically known type.
pub trait ParamKind {
    const NAME: &'static str;
    type Value<'t>;

    /// Interprets a decoded value.
    fn read(value: Cow<'_, str>) -> Option<Self::Value<'_>>;

    /// Produces the decoded form of a value.
    fn write<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str>;
}

macro_rules! text_params {
    ($($(#[$meta:meta])* $kind:ident = $name:literal;)+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl ParamKind for $kind {
            const NAME: &'static str = $name;
            type Value<'t> = Cow<'t, str>;

            fn read(value: Cow<'_, str>) -> Option<Self::Value<'_>> {
                Some(value)
            }

            fn write<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str> {
                Cow::Borrowed(value)
            }
        }
    )+};
}

macro_rules! token_params {
    ($($(#[$meta:meta])* $kind:ident = $name:literal as $token:ty;)+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl ParamKind for $kind {
            const NAME: &'static str = $name;
            type Value<'t> = Token<$token, Box<Name>>;

            fn read(value: Cow<'_, str>) -> Option<Self::Value<'_>> {
                match value.parse() {
                    Ok(known) => Some(Token::Known(known)),
                    Err(_) => Some(Token::Unknown(Name::new(&value).ok()?.into())),
                }
            }

            fn write<'v>(value: &'v Self::Value<'_>) -> Cow<'v, str> {
                match value {
                    Token::Known(known) => known.to_string().into(),
                    Token::Unknown(name) => name.as_str().into(),
                }
            }
        }
    )+};
}

text_params! {
    /// `CN` (RFC 5545 §3.2.2).
    CommonName = "CN";
    /// `TZID` (RFC 5545 §3.2.19).
    TzId = "TZID";
}

token_params! {
    /// `PARTSTAT` (RFC 5545 §3.2.12).
    PartStat = "PARTSTAT" as ParticipationStatus;
    /// `ROLE` (RFC 5545 §3.2.16).
    Role = "ROLE" as ParticipationRole;
}

/// `RSVP` (RFC 5545 §3.2.17).
#[derive(Debug, Clone, Copy)]
pub enum Rsvp {}

impl ParamKind for Rsvp {
    const NAME: &'static str = "RSVP";
    type Value<'t> = bool;

    fn read(value: Cow<'_, str>) -> Option<bool> {
        match value {
            v if v.eq_ignore_ascii_case("TRUE") => Some(true),
            v if v.eq_ignore_ascii_case("FALSE") => Some(false),
            _ => None,
        }
    }

    fn write<'v>(value: &'v bool) -> Cow<'v, str> {
        if *value { "TRUE" } else { "FALSE" }.into()
    }
}
