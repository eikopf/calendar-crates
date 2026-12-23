//! Kinds of component.

use std::borrow::Cow;

/// A component with a statically known name.
///
/// The properties available in a component are given by implementations of
/// [`OnceIn`](crate::property::OnceIn) and [`ManyIn`](crate::property::ManyIn).
pub trait ComponentKind {
    /// The name of the component.
    /// The name of the component.
    const NAME: &'static str;
}

/// A component which may occur within the component `C`.
pub trait ChildOf<C: ComponentKind>: ComponentKind {}

macro_rules! components {
    ($($(#[$meta:meta])* $kind:ident = $name:literal in [$($parent:ident),*];)+) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, Copy)]
        pub enum $kind {}

        impl ComponentKind for $kind {
            const NAME: &'static str = $name;
        }

        $(impl ChildOf<$parent> for $kind {})*
    )+

        /// Returns the components in which `name` may occur, or `None` if it is unknown.
        pub(crate) fn parents_of(name: &str) -> Option<&'static [&'static str]> {
            $(if name.eq_ignore_ascii_case($name) {
                return Some(&[$($parent::NAME),*]);
            })+
            None
        }

        /// Detaches a component name from its source, copying only if it is unusual.
        pub(crate) fn detach_name(name: Cow<'_, str>) -> Cow<'static, str> {
            match &*name {
                $($name => Cow::Borrowed($name),)+
                _ => Cow::Owned(name.into_owned()),
            }
        }
    };
}

components! {
    /// `VCALENDAR` (RFC 5545 §3.4).
    Calendar = "VCALENDAR" in [];
    /// `VEVENT` (RFC 5545 §3.6.1).
    Event = "VEVENT" in [Calendar];
    /// `VTODO` (RFC 5545 §3.6.2).
    Todo = "VTODO" in [Calendar];
    /// `VJOURNAL` (RFC 5545 §3.6.3).
    Journal = "VJOURNAL" in [Calendar];
    /// `VFREEBUSY` (RFC 5545 §3.6.4).
    FreeBusy = "VFREEBUSY" in [Calendar];
    /// `VTIMEZONE` (RFC 5545 §3.6.5).
    TimeZone = "VTIMEZONE" in [Calendar];
    /// `STANDARD` (RFC 5545 §3.6.5).
    Standard = "STANDARD" in [TimeZone];
    /// `DAYLIGHT` (RFC 5545 §3.6.5).
    Daylight = "DAYLIGHT" in [TimeZone];
    /// `VALARM` (RFC 5545 §3.6.6, RFC 9074).
    Alarm = "VALARM" in [Event, Todo];
    /// `PARTICIPANT` (RFC 9073 §7.1).
    Participant = "PARTICIPANT" in [Event, Todo, Journal, FreeBusy];
    /// `VLOCATION` (RFC 9073 §7.2).
    Location = "VLOCATION" in [Event, Todo, Journal, FreeBusy, Participant, Alarm];
    /// `VRESOURCE` (RFC 9073 §7.3).
    Resource = "VRESOURCE" in [Event, Todo, Journal, FreeBusy, Participant];
}
