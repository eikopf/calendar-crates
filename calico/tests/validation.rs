//! Tests for validation.

use calico::{
    CheckedView, Component, Document, Level, Property, ViolationKind,
    component::{Alarm, Calendar, Event},
    date,
    property::*,
    time,
    value::{
        Attachment, DateTime, DateTimeOrDate, ExDateSeq, Name as NameToken, RDateSeq, TimeFormat,
        Uid as UidStr, Utc,
    },
};
use proptest::{collection::vec, prelude::*, sample::select};

/// Validates a calendar with the given components, returning the messages.
fn validate(components: &str) -> Vec<String> {
    messages(components, Level::Recommendation)
}

fn violated_requirements(components: &str) -> Vec<String> {
    messages(components, Level::Requirement)
}

fn messages(components: &str, level: Level) -> Vec<String> {
    let source = format!(
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:x\n{}\nEND:VCALENDAR\n",
        components.trim()
    );
    let document = Document::parse(source.as_bytes()).unwrap();
    assert_eq!(document.skipped, []);
    let violations = document.validate();
    let violations = violations.iter().filter(|v| v.level() >= level);
    violations
        .map(|v| format!("{}: {}", v.component, v.kind))
        .collect()
}

/// Checks the requirements violated by adding lines to an otherwise valid component.
#[track_caller]
fn check(name: &str, lines: &str, expected: &[&str]) {
    let base = match name {
        "VEVENT" | "VTODO" | "VJOURNAL" | "VFREEBUSY" => "UID:1\nDTSTAMP:20200101T000000Z",
        _ => "",
    };
    let messages = violated_requirements(&format!("BEGIN:{name}\n{base}\n{lines}\nEND:{name}"));
    let expected: Vec<_> = expected
        .iter()
        .map(|message| format!("{name}: {message}"))
        .collect();
    assert_eq!(messages, expected, "{lines}");
}

#[track_caller]
fn check_event(lines: &str, expected: &[&str]) {
    check(
        "VEVENT",
        &format!("DTSTART:20200101T000000Z\n{lines}"),
        expected,
    );
}

#[track_caller]
fn check_alarm(lines: &str, expected: &[&str]) {
    let messages = validate(&format!(
        "BEGIN:VEVENT\nUID:1\nDTSTAMP:20200101T000000Z\nDTSTART:20200101T000000Z\n\
         BEGIN:VALARM\n{lines}\nEND:VALARM\nEND:VEVENT"
    ));
    let expected: Vec<_> = expected
        .iter()
        .map(|message| format!("VALARM: {message}"))
        .collect();
    assert_eq!(messages, expected, "{lines}");
}

#[test]
fn conforming_calendars_have_no_violations() {
    let source = r#"BEGIN:VTIMEZONE
TZID:America/New_York
LAST-MODIFIED:20050809T050000Z
BEGIN:STANDARD
DTSTART:19671029T020000
RRULE:FREQ=YEARLY;UNTIL=20061029T060000Z;BYMONTH=10;BYDAY=-1SU
TZOFFSETFROM:-0400
TZOFFSETTO:-0500
TZNAME:EST
END:STANDARD
BEGIN:DAYLIGHT
DTSTART:19870405T020000
RRULE:FREQ=YEARLY;UNTIL=20060402T070000Z;BYMONTH=4;BYDAY=1SU
TZOFFSETFROM:-0500
TZOFFSETTO:-0400
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VEVENT
DTSTAMP:19980309T231000Z
UID:guid-1.example.com
ORGANIZER:mailto:mrbig@example.com
ATTENDEE;RSVP=TRUE;ROLE=REQ-PARTICIPANT;CUTYPE=GROUP;CN="Doe, J.":
 mailto:employee-A@example.com
DESCRIPTION:Project XYZ Review Meeting\, part 2\;\n
CATEGORIES:MEETING,WORK
CLASS:PUBLIC
DTSTART;TZID=America/New_York:19980312T083000
DTEND;VALUE=DATE-TIME;TZID=America/New_York:19980312T093000
RRULE:FREQ=WEEKLY;UNTIL=19980512T123000Z
EXDATE;TZID=America/New_York:19980319T083000
RDATE;VALUE=PERIOD:19980401T083000Z/PT5H30M,19980402T083000Z/P1W
GEO:37.386013;-122.082932
ATTACH;FMTTYPE=image/png:http://example.com/a.png
IMAGE;VALUE=URI:http://example.com/i.png
REQUEST-STATUS:2.8;Success\, repeating event ignored.;RRULE:FREQ=DAILY
X-ANYTHING;X-P=a,b:goes; really, anything
BEGIN:VALARM
ACTION:DISPLAY
DESCRIPTION:soon
TRIGGER;RELATED=END:-PT5M
REPEAT:2
DURATION:PT1M
END:VALARM
BEGIN:X-COMPONENT
SUMMARY:unknown;components;are;not;checked
END:X-COMPONENT
END:VEVENT
BEGIN:VEVENT
UID:2
DTSTAMP:19980309T231000Z
DTSTART;VALUE=DATE:19980313
DTEND;VALUE=DATE:19980314
RRULE:FREQ=DAILY;UNTIL=19980320
END:VEVENT
BEGIN:VTODO
UID:3
DTSTAMP:19980309T231000Z
DTSTART:19980313T100000
DUE:19980313T100001
END:VTODO
BEGIN:VFREEBUSY
UID:4
DTSTAMP:19980309T231000Z
DTSTART:19980313T000000Z
DTEND:19980314T000000Z
FREEBUSY;FBTYPE=BUSY:19980313T010000Z/PT1H,19980313T030000Z/PT1H
END:VFREEBUSY"#;
    assert_eq!(validate(source), Vec::<String>::new());
}

#[test]
fn calendars() {
    let messages = |source: &str| -> Vec<String> {
        let document = Document::parse(source.as_bytes()).unwrap();
        document
            .validate()
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(
        messages("BEGIN:VCALENDAR\nVERSION:2.5\nMETHOD:a\nMETHOD:b\nEND:VCALENDAR\n"),
        [
            "line 1: VCALENDAR: PRODID is missing",
            "line 4: VCALENDAR: METHOD occurs more than once",
            "line 2: VCALENDAR: invalid VERSION: unexpected input at byte 0 of the value",
            "line 1: VCALENDAR: there must be at least one component",
        ]
    );
    assert_eq!(
        messages("BEGIN:VTIMEZONE\nTZID:x\nEND:VTIMEZONE\n"),
        [
            "line 1: VTIMEZONE: there must be at least one STANDARD or DAYLIGHT",
            "line 1: VTIMEZONE: VTIMEZONE is not permitted here",
        ]
    );
}

#[test]
fn contents() {
    check(
        "VEVENT",
        "",
        &["an event in a calendar without a METHOD requires DTSTART"],
    );
    check_event("SUMMARY:a\nSUMMARY:b", &["SUMMARY occurs more than once"]);
    check_event("COMMENT:a\nCOMMENT:b", &[]);
    check_event("REPEAT:1", &["REPEAT is not permitted here"]);
    check_event(
        "BEGIN:VEVENT\nUID:2\nDTSTAMP:20200101T000000Z\nDTSTART:20200101T000000Z\nEND:VEVENT",
        &["VEVENT is not permitted here"],
    );
    let messages = validate("BEGIN:VJOURNAL\nEND:VJOURNAL");
    assert_eq!(
        messages,
        ["VJOURNAL: DTSTAMP is missing", "VJOURNAL: UID is missing"]
    );
}

#[test]
fn values() {
    let nonconforming = |name| vec![format!("the value of {name} is not strictly well-formed")];
    for (line, name) in [
        ("SUMMARY:a;b", "SUMMARY"),
        ("SUMMARY:a,b", "SUMMARY"),
        ("SUMMARY:a\\b", "SUMMARY"),
        ("SUMMARY:a\\", "SUMMARY"),
        ("SUMMARY:a\x07", "SUMMARY"),
        ("CATEGORIES:a;b", "CATEGORIES"),
        ("REQUEST-STATUS:2.0", "REQUEST-STATUS"),
        ("REQUEST-STATUS:2.0;a,b", "REQUEST-STATUS"),
        ("ATTACH:Basso", "ATTACH"),
        ("URL:http://a b", "URL"),
        ("DURATION:P1W2D", "DURATION"),
        ("DURATION:PT1H1S", "DURATION"),
        ("RRULE:FREQ=DAILY;", "RRULE"),
        ("RDATE;VALUE=PERIOD:20200101T000000Z/P1W1D", "RDATE"),
    ] {
        let expected = nonconforming(name);
        check_event(
            line,
            &expected.iter().map(String::as_str).collect::<Vec<_>>(),
        );
    }
    check_event(
        "SEQUENCE:x",
        &["invalid SEQUENCE: unexpected input at byte 0 of the value"],
    );
}

#[test]
fn value_types() {
    let mismatch =
        |name, actual, declared| format!("{name} should have VALUE={actual}, but has {declared}");
    for (line, expected) in [
        ("DTEND:20200102", Some(("DTEND", "DATE", "no VALUE"))),
        (
            "SUMMARY;VALUE=URI:a",
            Some(("SUMMARY", "TEXT", "VALUE=URI")),
        ),
        ("SUMMARY;VALUE=text:a", None),
        ("CONFERENCE:a:b", Some(("CONFERENCE", "URI", "no VALUE"))),
        (
            "ATTACH;ENCODING=BASE64:aGk=",
            Some(("ATTACH", "BINARY", "no VALUE")),
        ),
        (
            "RDATE:20200102T000000Z/PT1H",
            Some(("RDATE", "PERIOD", "no VALUE")),
        ),
        ("ATTENDEE;VALUE=CAL-ADDRESS:mailto:a", None),
    ] {
        let mut expected: Vec<_> = expected
            .map(|(n, a, d)| mismatch(n, a, d))
            .into_iter()
            .collect();
        if line.starts_with("DTEND") {
            expected.push("DTEND does not take the same form as DTSTART".into());
        }
        check_event(
            line,
            &expected.iter().map(String::as_str).collect::<Vec<_>>(),
        );
    }
}

#[test]
fn parameters() {
    check_event(
        "ATTENDEE;RSVP=maybe:mailto:a",
        &["invalid RSVP on ATTENDEE: unexpected input at byte 0 of the value"],
    );
    check_event(
        "ATTENDEE;CN=a,b:mailto:a",
        &["the value of CN on ATTENDEE is not strictly well-formed"],
    );
    check_event("ATTENDEE;CN=\"a,b\":mailto:a", &[]);
    check_event(
        "ATTENDEE;CN=a;cn=b:mailto:a",
        &["cn occurs more than once on ATTENDEE"],
    );
}

#[test]
fn time_zones() {
    check_event(
        "RECURRENCE-ID;TZID=Nowhere:20200101T000000",
        &["the time zone \"Nowhere\" of RECURRENCE-ID is not defined"],
    );
    check_event("RECURRENCE-ID;TZID=/global:20200101T000000", &[]);
    let inapplicable = |name| {
        format!("TZID cannot be used with {name}, which is or must be a date or a time in UTC")
    };
    check_event(
        "RECURRENCE-ID;TZID=/x:20200101T000000Z",
        &[&inapplicable("RECURRENCE-ID")],
    );
    check_event(
        "RECURRENCE-ID;VALUE=DATE;TZID=/x:20200101",
        &[&inapplicable("RECURRENCE-ID")],
    );
    check_event(
        "CREATED;TZID=/x:20200101T000000Z",
        &[&inapplicable("CREATED")],
    );

    let zone = "BEGIN:VTIMEZONE\nTZID:x\nBEGIN:STANDARD\nDTSTART:20200101T000000Z\nTZOFFSETFROM:+0100\n\
                TZOFFSETTO:-0000\nRRULE:FREQ=YEARLY;UNTIL=20210101T000000\nEND:STANDARD\nEND:VTIMEZONE\n";
    assert_eq!(
        validate(&zone.repeat(2)),
        [
            &["VTIMEZONE: the time zone \"x\" is defined more than once"][..],
            &[
                "STANDARD: the value of TZOFFSETTO is not strictly well-formed",
                "STANDARD: DTSTART must be a local time without a TZID",
                "STANDARD: UNTIL must be a time in UTC",
            ]
            .repeat(2),
        ]
        .concat()
    );
}

#[test]
fn starts_and_ends() {
    let form = "DTEND does not take the same form as DTSTART";
    let late = "DTEND is not later than DTSTART";
    check_event("DTEND:20200101T000001Z", &[]);
    check_event("DTEND:20200101T000000Z", &[late]);
    check_event("DTEND:20200102T000000", &[form]);
    // The offset between the two is unknown, so nothing can be said about their order.
    check_event("DTEND;TZID=/x:19990101T000000", &[]);
    check_event(
        "DTEND:20200102T000000Z\nDURATION:P1D",
        &["DURATION cannot be combined with DTEND"],
    );
    check_event("DURATION:-P1D", &["DURATION must be positive"]);
    check_event("DURATION:PT0S", &["DURATION must be positive"]);
    check(
        "VEVENT",
        "DTSTART;VALUE=DATE:20200101\nDTEND;VALUE=DATE:20200101",
        &[late],
    );
    check(
        "VEVENT",
        "DTSTART;VALUE=DATE:20200101\nDURATION:P1DT1H",
        &["DURATION must be a number of days or weeks, since DTSTART is a date"],
    );
    check("VTODO", "DURATION:P1D", &["DURATION requires DTSTART"]);
    check("VTODO", "DUE:20200101T000000", &[]);
    check(
        "VFREEBUSY",
        "DTSTART:20200101T000000\nFREEBUSY:20200101T000000/PT1H",
        &["DTSTART must be a time in UTC", "FREEBUSY must be in UTC"],
    );
}

#[test]
fn recurrence_ends() {
    let mismatch = "UNTIL does not take the same form as DTSTART";
    check_event("RRULE:FREQ=DAILY;UNTIL=20200102T000000Z", &[]);
    check_event("RRULE:FREQ=DAILY;UNTIL=20200102T000000", &[mismatch]);
    check_event("RRULE:FREQ=DAILY;UNTIL=20200102", &[mismatch]);
    let check = |start: &str, until: &str, expected: &[&str]| {
        check(
            "VEVENT",
            &format!("DTSTART{start}\nRRULE:FREQ=DAILY;UNTIL={until}"),
            expected,
        );
    };
    check(":20200101T000000", "20200102T000000", &[]);
    check(":20200101T000000", "20200102T000000Z", &[mismatch]);
    check(";TZID=/x:20200101T000000", "20200102T000000Z", &[]);
    check(";TZID=/x:20200101T000000", "20200102T000000", &[mismatch]);
    check(";VALUE=DATE:20200101", "20200102T000000Z", &[mismatch]);
}

#[test]
fn alarms() {
    check_alarm("", &["ACTION is missing", "TRIGGER is missing"]);
    check_alarm(
        "ACTION:AUDIO\nTRIGGER:-PT5M\nREPEAT:1",
        &["REPEAT requires DURATION"],
    );
    check_alarm(
        "ACTION:AUDIO\nTRIGGER:-PT5M\nDURATION:PT1M",
        &["DURATION requires REPEAT"],
    );
    check_alarm(
        "ACTION:AUDIO\nTRIGGER:-PT5M\nATTACH:a:b\nATTACH:c:d",
        &["ATTACH occurs more than once"],
    );
    check_alarm(
        "ACTION:DISPLAY\nTRIGGER:-PT5M",
        &["a DISPLAY alarm requires DESCRIPTION"],
    );
    check_alarm(
        "ACTION:EMAIL\nTRIGGER:-PT5M\nSUMMARY:a",
        &[
            "an EMAIL alarm requires DESCRIPTION",
            "an EMAIL alarm requires ATTENDEE",
        ],
    );
    check_alarm("ACTION:X-CUSTOM\nTRIGGER:-PT5M", &[]);
    check_alarm(
        "ACTION:AUDIO\nTRIGGER;VALUE=DATE-TIME:20200101T000000Z",
        &[],
    );
    check_alarm(
        "ACTION:AUDIO\nTRIGGER;RELATED=END:-PT5M",
        &["a relative TRIGGER requires DTEND, or DTSTART and DURATION, in the event"],
    );
}

// ============================================================================
// Checked views
// ============================================================================

#[test]
fn checked_views_disregard_violations_which_do_not_impede_reading() {
    let source = b"BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:x;y\nBEGIN:VEVENT\nUID:1\n\
        DTSTAMP:20200101T000000Z\nDTEND:20190101\nBEGIN:VALARM\nACTION:AUDIO\nTRIGGER:-PT5M\n\
        ATTACH;VALUE=URI:Pop\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR\n";
    let document = Document::parse(source).unwrap();
    assert!(!document.validate().is_empty());

    let calendar = document.components[0]
        .view::<Calendar>()
        .unwrap()
        .check()
        .unwrap();
    assert_eq!(calendar.require::<ProdId>().value, "x;y");
    let event = calendar.children::<Event>().next().unwrap();
    assert_eq!(event.require::<Uid>().value.as_str(), "1");
    assert_eq!(event.get::<DtStart>(), None);
    let alarm = event.children::<Alarm>().next().unwrap();
    assert_eq!(alarm.get_all::<Attach>().count(), 1);
}

#[test]
fn unreadable_components_are_rejected() {
    let source = b"BEGIN:VEVENT\nUID:1\nSUMMARY:a;b\nDTSTAMP:20200101T000000\n\
        BEGIN:VALARM\nACTION:AUDIO\nEND:VALARM\nEND:VEVENT\n";
    let document = Document::parse(source).unwrap();
    let violations = document.components[0]
        .view::<Event>()
        .unwrap()
        .check()
        .unwrap_err();
    let kinds: Vec<_> = violations
        .iter()
        .map(|v| (v.source_line.unwrap().get(), &v.kind))
        .collect();
    assert!(matches!(
        kinds[..],
        [
            (
                4,
                ViolationKind::UnreadableProperty {
                    name: "DTSTAMP",
                    ..
                }
            ),
            (5, ViolationKind::MissingProperty { name: "TRIGGER" }),
        ]
    ));
}

/// Reads everything of an event, which must not panic.
fn read_all(event: CheckedView<'_, '_, Event>) {
    macro_rules! read {
        (required: $($required:ident),+; once: $($once:ident),+; many: $($many:ident),+;) => {
            $(let _ = event.require::<$required>();)+
            $(let _ = event.get::<$once>();)+
            $(event.get_all::<$many>().for_each(drop);)+
        };
    }
    read! {
        required: DtStamp, Uid;
        once: Class, Color, Created, Description, DtEnd, DtStart, Duration, Geo, LastModified,
            Location, Organizer, Priority, RecurrenceId, Sequence, Status, Summary, Transp, Url;
        many: Attach, Attendee, Categories, Comment, Conference, Contact, ExDate, ExRule, Image,
            RDate, RRule, RelatedTo, RequestStatus, Resources, StructuredData, StyledDescription;
    }
    for alarm in event.children::<Alarm>() {
        let _ = (alarm.require::<Action>(), alarm.require::<Trigger>());
    }
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..Default::default() })]

    /// A successful check guarantees that nothing can go wrong when reading.
    #[test]
    fn checked_views_can_be_read(
        names in vec(select(vec![
            "UID", "DTSTAMP", "DTSTART", "DTEND", "DURATION", "RRULE", "EXDATE", "RDATE", "SUMMARY",
            "CATEGORIES", "GEO", "ATTACH", "REQUEST-STATUS", "STRUCTURED-DATA", "TRIGGER",
        ]), 0..6),
        values in vec(select(vec![
            ":20200101", ":20200101T000000Z", ";TZID=x:20200101T000000", ":PT1H", ":-P1D", ":1;2",
            ";VALUE=BINARY:aGk=", ";VALUE=BINARY:?", ":FREQ=DAILY", ":2.0;x", ":\u{e9}", ":", ":a\\",
            ":20200101T000000Z/PT1H", ";VALUE=URI:x", ";=;;\"=:,;:",
        ]), 6),
        is_complete: bool,
    ) {
        let mut source = String::from("BEGIN:VEVENT\n");
        if is_complete {
            source += "UID:1\nDTSTAMP:20200101T000000Z\n";
        }
        for (name, value) in names.iter().zip(&values) {
            source += &format!("{name}{value}\n");
        }
        source += "END:VEVENT\n";
        let document = Document::parse(source.as_bytes()).unwrap();
        // Validation must not panic either.
        let _ = document.validate();
        if let Ok(event) = document.components[0].view::<Event>().unwrap().check() {
            read_all(event);
        }
    }

    /// Anything can be validated.
    #[test]
    fn arbitrary_properties_can_be_validated(lines in vec(vec(any::<u8>(), 0..40), 0..6)) {
        let mut source = b"BEGIN:VEVENT\n".to_vec();
        for line in &lines {
            source.extend(b"DTSTART;TZID=");
            source.extend(line.iter().filter(|&&b| b != b'\n'));
            source.push(b'\n');
        }
        source.extend(b"END:VEVENT\n");
        let _ = Document::parse(&source).unwrap().validate();
    }

    /// Text and URIs are always written in accordance with the grammar.
    #[test]
    fn written_text_conforms(text in "[ab\r\n\t\"^,;:=\\\\é ]{0,60}") {
        let mut component = Component::new(NameToken::new("VEVENT").unwrap());
        let mut event = component.view_mut::<Event>().unwrap();
        event.set::<Summary>(&text.as_str().into());
        let attendee = std::borrow::Cow::Borrowed(calico::value::Uri::new("mailto:a"));
        event.push::<Attendee>(&attendee).set_param::<calico::param::CommonName>(&text.as_str().into());
        event.push::<Categories>(&vec![text.as_str().into(), "x".into()]);
        event.set::<Uid>(&std::borrow::Cow::Borrowed(UidStr::new(&text)));
        event.set::<DtStamp>(&DateTime { date: date!(2020;1;1), time: time!(0;0;0), marker: Utc });
        prop_assert_eq!(component.validate(), []);
    }
}

#[test]
fn written_values_declare_their_types() {
    let mut component = Component::new(NameToken::new("VEVENT").unwrap());
    let mut event = component.view_mut::<Event>().unwrap();
    let date_time = DateTime {
        date: date!(2020;1;1),
        time: time!(0;0;0),
        marker: TimeFormat::Utc,
    };
    event.set::<DtStamp>(&DateTime {
        date: date!(2020;1;1),
        time: time!(0;0;0),
        marker: Utc,
    });
    event.set::<Uid>(&std::borrow::Cow::Borrowed(UidStr::new("1")));
    event.set::<DtStart>(&DateTimeOrDate::Date(date!(2020;1;1)));
    event.push::<ExDate>(&ExDateSeq::Date(vec![date!(2020;1;1)]));
    event.push::<RDate>(&RDateSeq::DateTime(vec![date_time]));
    event.push::<Image>(&Attachment::Binary(vec![1, 2, 3]));
    event.push::<Attach>(&Attachment::Binary(vec![1, 2, 3]));
    // Data should not be included directly, but that is for the user to decide.
    let mut violations = component.validate();
    violations.retain(|violation| violation.level() == Level::Requirement);
    assert_eq!(violations, []);
}

// ============================================================================
// Parameters in context
// ============================================================================

/// Checks the violations of a single component, including recommendations.
#[track_caller]
fn check_all(name: &str, lines: &str, expected: &[(Level, &str)]) {
    let source = format!(
        "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:x\nBEGIN:{name}\nUID:1\nDTSTAMP:20200101T000000Z\n\
         {lines}\nEND:{name}\nEND:VCALENDAR\n"
    );
    let document = Document::parse(source.as_bytes()).unwrap();
    let violations = document.validate();
    let actual: Vec<_> = violations
        .iter()
        .map(|v| (v.level(), v.kind.to_string()))
        .collect();
    let expected: Vec<_> = expected.iter().map(|&(l, m)| (l, m.to_owned())).collect();
    assert_eq!(actual, expected, "{lines}");
}

use Level::{Recommendation as Should, Requirement as Must};

#[test]
fn parameters_are_defined_for_particular_properties() {
    let check = |line: &str, expected: &[(Level, &str)]| {
        check_all("VTODO", line, expected);
    };
    check("SUMMARY;LANGUAGE=en;ALTREP=\"a:b\":x", &[]);
    check(
        "SUMMARY;RSVP=TRUE:x",
        &[(Should, "RSVP is not defined for SUMMARY")],
    );
    check(
        "CATEGORIES;ALTREP=\"a:b\":x",
        &[(Should, "ALTREP is not defined for CATEGORIES")],
    );
    check(
        "SUMMARY;TZID=/x:x",
        &[(Should, "TZID is not defined for SUMMARY")],
    );
    // This is permitted by the definition of the parameter, but not by that of the property.
    check("ORGANIZER;CUTYPE=ROOM:mailto:a", &[]);
    // These are defined for any property.
    check("SUMMARY;DERIVED=TRUE;LABEL=x:x", &[]);
    // Nothing is known about these.
    check("SUMMARY;X-Y=1;LINKREL=2:x", &[]);
    check("X-SUMMARY;RSVP=TRUE:x", &[]);
}

#[test]
fn parameters_depend_on_context() {
    let check = |line: &str, expected: &[(Level, &str)]| {
        check_all("VTODO", line, expected);
    };
    check("ATTENDEE;ORDER=1:mailto:a", &[]);
    check(
        "SUMMARY;ORDER=1:x",
        &[(
            Must,
            "ORDER on SUMMARY must not occur, since the property cannot be repeated",
        )],
    );
    check("ATTENDEE;SENT-BY=\"MAILTO:b\":mailto:a", &[]);
    check(
        "ATTENDEE;SENT-BY=\"http://b\":mailto:a",
        &[(Must, "SENT-BY on ATTENDEE must be a mailto URI")],
    );
    check("ATTENDEE;EMAIL=b:mailto:a", &[]);
    check(
        "ATTENDEE;EMAIL=A:mailto:a",
        &[(
            Should,
            "ATTENDEE should not have an EMAIL which is the same as its value",
        )],
    );
    check(
        "ATTENDEE;DIR=x:mailto:a",
        &[(
            Must,
            "the value of DIR on ATTENDEE is not strictly well-formed",
        )],
    );
    check(
        "ATTENDEE;MEMBER=\"mailto:x\",y:mailto:a",
        &[(
            Must,
            "the value of MEMBER on ATTENDEE is not strictly well-formed",
        )],
    );
}

#[test]
fn statuses_depend_on_the_component() {
    let start = "DTSTART:20200101T000000Z\n";
    let partstat = |status: &str| format!("{start}ATTENDEE;PARTSTAT={status}:mailto:a");
    let events = (
        Must,
        "PARTSTAT on ATTENDEE must be a status which applies to events",
    );
    let journals = (
        Must,
        "PARTSTAT on ATTENDEE must be a status which applies to journals",
    );
    check_all("VEVENT", &partstat("DELEGATED"), &[]);
    check_all("VEVENT", &partstat("X-CUSTOM"), &[]);
    check_all("VEVENT", &partstat("COMPLETED"), &[events]);
    check_all("VTODO", &partstat("COMPLETED"), &[]);
    check_all("VJOURNAL", &partstat("ACCEPTED"), &[]);
    check_all("VJOURNAL", &partstat("TENTATIVE"), &[journals]);

    let status = |status: &str| format!("{start}STATUS:{status}");
    check_all("VEVENT", &status("CONFIRMED"), &[]);
    check_all(
        "VEVENT",
        &status("DRAFT"),
        &[(
            Must,
            "STATUS must be one of TENTATIVE, CONFIRMED, and CANCELLED",
        )],
    );
    check_all("VTODO", &status("IN-PROCESS"), &[]);
    check_all(
        "VTODO",
        &status("CONFIRMED"),
        &[(
            Must,
            "STATUS must be one of NEEDS-ACTION, COMPLETED, IN-PROCESS, and CANCELLED",
        )],
    );
    check_all("VJOURNAL", &status("FINAL"), &[]);
    check_all(
        "VJOURNAL",
        &status("COMPLETED"),
        &[(Must, "STATUS must be one of DRAFT, FINAL, and CANCELLED")],
    );
}

#[test]
fn data_should_be_described() {
    let check = |line: &str, expected: &[(Level, &str)]| {
        check_all("VTODO", line, expected);
    };
    let inline = (
        Should,
        "ATTACH should refer to a URI rather than containing the data itself",
    );
    check(
        "ATTACH;FMTTYPE=a/b;ENCODING=BASE64;VALUE=BINARY:aGk=",
        &[inline],
    );
    check(
        "ATTACH;ENCODING=BASE64;VALUE=BINARY:aGk=",
        &[
            inline,
            (
                Should,
                "ATTACH should have a FMTTYPE, since it contains data",
            ),
        ],
    );
    check(
        "ATTACH;FMTTYPE=a/b;VALUE=BINARY:aGk=",
        &[(Must, "ENCODING is missing on ATTACH"), inline],
    );

    check(
        "STRUCTURED-DATA;VALUE=TEXT;FMTTYPE=a/b;SCHEMA=\"a:b\":x",
        &[],
    );
    check(
        "STRUCTURED-DATA;VALUE=TEXT:x",
        &[
            (Must, "FMTTYPE is missing on STRUCTURED-DATA"),
            (Must, "SCHEMA is missing on STRUCTURED-DATA"),
        ],
    );
    check(
        "STRUCTURED-DATA;VALUE=URI:a:b",
        &[(Should, "STRUCTURED-DATA should have a SCHEMA")],
    );

    let derived = (
        Must,
        "DERIVED on STYLED-DESCRIPTION must be TRUE on all but one occurrence",
    );
    let styled = |a: &str, b: &str| {
        format!("STYLED-DESCRIPTION;VALUE=TEXT{a}:x\nSTYLED-DESCRIPTION;VALUE=TEXT{b}:y")
    };
    check(&styled("", ";DERIVED=TRUE"), &[]);
    check(&styled(";DERIVED=FALSE", ";DERIVED=TRUE"), &[]);
    check(&styled("", ""), &[derived]);
    check(&styled(";DERIVED=TRUE", ";DERIVED=TRUE"), &[derived]);
    check("STYLED-DESCRIPTION;VALUE=TEXT;DERIVED=TRUE:x", &[]);
}

#[test]
fn recommendations() {
    let rrule = "DTSTART:20200101T000000Z\nRRULE:FREQ=DAILY\n";
    check_all("VEVENT", rrule, &[]);
    check_all(
        "VEVENT",
        &format!("{rrule}RRULE:FREQ=DAILY"),
        &[(Should, "RRULE should not occur more than once")],
    );

    let (first, second) = (
        "FREEBUSY:20200101T000000Z/PT1H",
        "FREEBUSY:20200102T000000Z/PT1H",
    );
    check_all(
        "VFREEBUSY",
        &format!("DTSTART:20200101T000000Z\n{first}\n{second}"),
        &[],
    );
    check_all(
        "VFREEBUSY",
        &format!("{second}\nDTSTART:20200101T000000Z\n{first}"),
        &[
            (Should, "DTSTART should precede every FREEBUSY"),
            (Should, "FREEBUSY should be sorted in ascending order"),
        ],
    );

    let messages = validate(
        "BEGIN:VTIMEZONE\nTZID:x\nTZURL:file:///x\nBEGIN:STANDARD\nDTSTART:20200101T000000\n\
         TZOFFSETFROM:+0100\nTZOFFSETTO:+0100\nEND:STANDARD\nEND:VTIMEZONE",
    );
    let expected = "VTIMEZONE: TZURL should be accessible to others, rather than being a file";
    assert_eq!(messages, [expected]);
}

#[test]
fn names_of_calendars_differ_by_language() {
    let names = "NAME:a\nNAME;LANGUAGE=en:b\nNAME;LANGUAGE=EN:c\nBEGIN:X-Y\nEND:X-Y";
    let expected = "VCALENDAR: NAME must be in a different language each time it occurs";
    assert_eq!(validate(names), [expected]);
}

/// Addresses must be quoted even if they are not URIs, and so would not otherwise need to be.
#[test]
fn addresses_are_quoted() {
    let mut property = Property::new::<UriRef>(
        NameToken::new("ATTENDEE").unwrap(),
        &std::borrow::Cow::Borrowed(calico::value::Uri::new("mailto:a")),
    )
    .unwrap();
    let address = std::borrow::Cow::Borrowed(calico::value::Uri::new("nobody"));
    property.set_param::<calico::param::Member>(&vec![address]);
    assert_eq!(
        format!("{property:?}"),
        r#"Property("ATTENDEE;MEMBER=\"nobody\":mailto:a")"#
    );
}

// ============================================================================
// Recurrence rules
// ============================================================================

#[test]
fn parts_of_recurrence_rules() {
    let check = |start: &str, rule: &str, expected: &[&str]| {
        for name in ["RRULE", "EXRULE"] {
            check(
                "VEVENT",
                &format!("DTSTART{start}\n{name}:{rule}"),
                expected,
            );
        }
    };
    let time = ":20200101T000000Z";
    let date = ";VALUE=DATE:20200101";

    let numbered =
        "BYDAY must be without numbers, unless FREQ is MONTHLY, or is YEARLY without BYWEEKNO";
    check(time, "FREQ=MONTHLY;BYDAY=1MO,TU", &[]);
    check(time, "FREQ=YEARLY;BYDAY=-1MO", &[]);
    check(time, "FREQ=YEARLY;BYWEEKNO=2;BYDAY=MO", &[]);
    check(time, "FREQ=YEARLY;BYWEEKNO=2;BYDAY=MO,1TU", &[numbered]);
    check(time, "FREQ=WEEKLY;BYDAY=MO,1TU", &[numbered]);
    check(time, "FREQ=DAILY;BYDAY=1MO", &[numbered]);

    check(time, "FREQ=MONTHLY;BYDAY=MO;BYSETPOS=-1", &[]);
    check(time, "FREQ=MONTHLY;BYMONTHDAY=1,2;BYSETPOS=-1", &[]);
    check(time, "FREQ=YEARLY;BYWEEKNO=1,2;BYSETPOS=-1", &[]);
    check(time, "FREQ=DAILY;BYHOUR=1,2;BYSETPOS=-1", &[]);
    check(
        time,
        "FREQ=MONTHLY;BYSETPOS=-1",
        &["BYSETPOS requires another BY part"],
    );

    let has_time =
        "BYHOUR, BYMINUTE, or BYSECOND cannot be combined with a DTSTART which is a date";
    check(time, "FREQ=DAILY;BYHOUR=1", &[]);
    check(date, "FREQ=DAILY;BYMONTH=1", &[]);
    check(date, "FREQ=DAILY;BYHOUR=1", &[has_time]);
    check(date, "FREQ=DAILY;BYSECOND=1", &[has_time]);
}

#[test]
fn order_and_calendar_system_of_recurrence_rules() {
    let nonconforming = &["the value of RRULE is not strictly well-formed"][..];
    check_event("RRULE:FREQ=DAILY;COUNT=1", &[]);
    check_event("RRULE:COUNT=1;FREQ=DAILY", nonconforming);
    check_event(
        "RRULE:RSCALE=CHINESE;FREQ=YEARLY;BYMONTH=5L;SKIP=FORWARD",
        &[],
    );
    check_event("RRULE:FREQ=YEARLY;SKIP=FORWARD;RSCALE=CHINESE", &[]);
    check_event("RRULE:FREQ=YEARLY;SKIP=FORWARD", nonconforming);
}

#[test]
fn starts_should_match_recurrence_rules() {
    let check = |start: &str, rule: &str, expected: &[(Level, &str)]| {
        check_all("VTODO", &format!("DTSTART{start}\nRRULE:{rule}"), expected);
    };
    let unsynchronized = (Should, "DTSTART should be an occurrence of the RRULE");
    let futile = (
        Should,
        "DTSTART should be an occurrence of the RRULE, which has none",
    );
    // January 1st 2020 was a Wednesday.
    check(":20200101T000000", "FREQ=WEEKLY;BYDAY=WE", &[]);
    check(
        ":20200101T000000",
        "FREQ=WEEKLY;BYDAY=TH",
        &[unsynchronized],
    );
    check(";VALUE=DATE:20200101", "FREQ=MONTHLY;BYDAY=1WE", &[]);
    check(
        ";VALUE=DATE:20200101",
        "FREQ=MONTHLY;BYDAY=2WE",
        &[unsynchronized],
    );
    check(
        ":20200101T000000",
        "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=30",
        &[futile],
    );
    // The end can only be compared with the start given the time zone, but is not needed.
    check(
        ";TZID=/x:20200101T000000",
        "FREQ=DAILY;UNTIL=20200301T000000Z",
        &[],
    );
    check(
        ":20200101T000000",
        "RSCALE=CHINESE;FREQ=YEARLY;BYMONTH=5",
        &[],
    );
}

/// Properties which the grammar of a component omits, but are nevertheless permitted.
#[test]
fn omissions_from_the_grammar() {
    // Erratum 7381 of RFC 9073.
    check_event(
        "BEGIN:VLOCATION\nUID:1\nURL:geo:40.443,-79.945\nEND:VLOCATION",
        &[],
    );
    // RFC 5545, section 3.8.5.1. Erratum 8398 reports that this contradicts the grammar.
    let zone = "BEGIN:VTIMEZONE\nTZID:x\nBEGIN:STANDARD\nDTSTART:20200101T000000\n\
        TZOFFSETFROM:+0100\nTZOFFSETTO:+0000\nRRULE:FREQ=YEARLY\nEXDATE:20210101T000000\n\
        END:STANDARD\nEND:VTIMEZONE";
    assert_eq!(validate(zone), Vec::<String>::new());
}

/// Checks an event in a calendar which defines a time zone `x` with daylight saving time from 2020.
#[track_caller]
fn check_zoned(event: &str, expected: &[&str]) {
    let zones = "BEGIN:VTIMEZONE\nTZID:x\nBEGIN:STANDARD\nDTSTART:20201025T030000\n\
        RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\n\
        END:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:20200329T020000\n\
        RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\n\
        END:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VTIMEZONE\nTZID:y\nBEGIN:STANDARD\n\
        DTSTART:20000101T000000\nTZOFFSETFROM:-0500\nTZOFFSETTO:-0500\nEND:STANDARD\nEND:VTIMEZONE";
    let event = format!("BEGIN:VEVENT\nUID:1\nDTSTAMP:20200101T000000Z\n{event}\nEND:VEVENT");
    let components = format!("{zones}\n{event}");
    let expected: Vec<_> = expected
        .iter()
        .map(|message| format!("VEVENT: {message}"))
        .collect();
    assert_eq!(validate(&components), expected);
}

#[test]
fn times_are_compared_across_time_zones() {
    let late = "DTEND is not later than DTSTART";
    // 10:00 is 08:00 in UTC, and 09:00 is 14:00 in UTC.
    let start = "DTSTART;TZID=x:20200701T100000";
    check_zoned(&format!("{start}\nDTEND;TZID=y:20200701T090000"), &[]);
    check_zoned(&format!("{start}\nDTEND:20200701T080001Z"), &[]);
    check_zoned(&format!("{start}\nDTEND:20200701T080000Z"), &[late]);
    check_zoned(&format!("{start}\nDTEND;TZID=y:20200701T030000"), &[late]);
}

#[test]
fn time_zones_should_define_the_times_which_use_them() {
    let undefined = "the time zone \"x\" is not defined at the time of DTSTART";
    check_zoned("DTSTART;TZID=x:20200329T030000", &[]);
    check_zoned("DTSTART;TZID=x:20200329T015959", &[undefined]);
}

#[test]
fn offsets_should_be_consistent() {
    let check = |from: &str, expected: &[&str]| {
        let zone = format!(
            "BEGIN:VTIMEZONE\nTZID:x\nBEGIN:STANDARD\nDTSTART:20201025T030000\n\
             TZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nEND:STANDARD\nBEGIN:DAYLIGHT\n\
             DTSTART:20210328T020000\nTZOFFSETFROM:{from}\nTZOFFSETTO:+0200\nEND:DAYLIGHT\n\
             END:VTIMEZONE"
        );
        assert_eq!(messages(&zone, Should), expected);
    };
    check("+0100", &[]);
    check(
        "+0000",
        &["DAYLIGHT: TZOFFSETFROM should always be the offset which was previously in effect"],
    );
}
