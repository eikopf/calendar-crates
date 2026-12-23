//! Types in the JSCalendar data model.

pub mod object;
pub mod set;
pub mod string;

pub use calendar_types::request_status;

/// Recurrence rule types.
pub mod rrule {
    pub use calendar_types::rrule::*;
}

/// Date and time types.
pub mod time {
    pub use calendar_types::{duration::*, primitive::*, time::*};
}
