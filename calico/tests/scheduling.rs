//! The requirements of scheduling messages.

use calico::{Document, Level, component::Calendar};

/// Validates a message, returning the violations of RFC 5546.
fn validate(method: &str, components: &str) -> Vec<String> {
    let source = format!("BEGIN:VCALENDAR\nMETHOD:{method}\n{components}\nEND:VCALENDAR\n");
    let document = Document::parse(source.as_bytes()).unwrap();
    let calendar = document.components[0].view::<Calendar>().unwrap();
    let violations = calendar.validate_message();
    violations
        .iter()
        .map(|v| format!("{}: {}", v.component, v.kind))
        .collect()
}

fn component(name: &str, lines: &str) -> String {
    format!("BEGIN:{name}\n{}\nEND:{name}", lines.trim())
}

/// A valid value for a property.
fn line(name: &str) -> String {
    let value = match name {
        "ATTENDEE" | "ORGANIZER" => "mailto:a@example.com",
        "DTSTART" => "20260101T000000Z",
        "DTEND" | "DUE" | "RECURRENCE-ID" | "EXDATE" | "RDATE" => "20260102T000000Z",
        "SEQUENCE" | "PRIORITY" => "1",
        "RRULE" => "FREQ=DAILY",
        "REQUEST-STATUS" => "2.0;Success",
        "FREEBUSY" => "20260101T000000Z/PT1H",
        "URL" => "https://example.com",
        _ => "x",
    };
    format!("{name}:{value}\n")
}

/// The required properties of every message, other than `UID` and `DTSTAMP`, and some of those which
/// are forbidden.
const MESSAGES: &[(&str, &str, &[&str], &[&str])] = &[
    (
        "VEVENT",
        "PUBLISH",
        &["DTSTART", "ORGANIZER", "SUMMARY"],
        &["ATTENDEE", "REQUEST-STATUS"],
    ),
    (
        "VEVENT",
        "REQUEST",
        &["ATTENDEE", "DTSTART", "ORGANIZER", "SUMMARY"],
        &["REQUEST-STATUS"],
    ),
    ("VEVENT", "REPLY", &["ATTENDEE", "ORGANIZER"], &[]),
    (
        "VEVENT",
        "ADD",
        &["DTSTART", "ORGANIZER", "SEQUENCE", "SUMMARY"],
        &[
            "EXDATE",
            "RDATE",
            "RECURRENCE-ID",
            "REQUEST-STATUS",
            "RRULE",
        ],
    ),
    (
        "VEVENT",
        "CANCEL",
        &["ORGANIZER", "SEQUENCE"],
        &["REQUEST-STATUS"],
    ),
    (
        "VEVENT",
        "REFRESH",
        &["ATTENDEE", "ORGANIZER"],
        &["DTSTART", "SEQUENCE", "SUMMARY", "URL"],
    ),
    (
        "VEVENT",
        "COUNTER",
        &["DTSTART", "ORGANIZER", "SEQUENCE", "SUMMARY"],
        &[],
    ),
    (
        "VEVENT",
        "DECLINECOUNTER",
        &["ATTENDEE", "ORGANIZER", "SEQUENCE"],
        &[],
    ),
    (
        "VTODO",
        "PUBLISH",
        &["DTSTART", "ORGANIZER", "PRIORITY", "SUMMARY"],
        &["ATTENDEE", "REQUEST-STATUS"],
    ),
    (
        "VTODO",
        "REQUEST",
        &["ATTENDEE", "DTSTART", "ORGANIZER", "PRIORITY", "SUMMARY"],
        &["REQUEST-STATUS"],
    ),
    ("VTODO", "REPLY", &["ATTENDEE", "ORGANIZER"], &[]),
    (
        "VTODO",
        "ADD",
        &["ORGANIZER", "PRIORITY", "SEQUENCE", "SUMMARY"],
        &[
            "EXDATE",
            "RDATE",
            "RECURRENCE-ID",
            "REQUEST-STATUS",
            "RRULE",
        ],
    ),
    (
        "VTODO",
        "CANCEL",
        &["ORGANIZER", "SEQUENCE"],
        &["REQUEST-STATUS"],
    ),
    // The organizer is required according to erratum 2097.
    (
        "VTODO",
        "REFRESH",
        &["ATTENDEE", "ORGANIZER"],
        &["COMMENT", "DUE", "PRIORITY", "SEQUENCE"],
    ),
    (
        "VTODO",
        "COUNTER",
        &["ATTENDEE", "ORGANIZER", "PRIORITY", "SUMMARY"],
        &[],
    ),
    (
        "VTODO",
        "DECLINECOUNTER",
        &["ATTENDEE", "ORGANIZER", "SEQUENCE"],
        &[],
    ),
    (
        "VJOURNAL",
        "PUBLISH",
        &["DESCRIPTION", "DTSTART", "ORGANIZER"],
        &["ATTENDEE", "REQUEST-STATUS"],
    ),
    (
        "VJOURNAL",
        "ADD",
        &["DESCRIPTION", "DTSTART", "ORGANIZER", "SEQUENCE"],
        &["ATTENDEE", "RDATE", "RECURRENCE-ID", "RRULE"],
    ),
    (
        "VJOURNAL",
        "CANCEL",
        &["ORGANIZER", "SEQUENCE"],
        &["ATTENDEE", "REQUEST-STATUS"],
    ),
    (
        "VFREEBUSY",
        "PUBLISH",
        &["DTEND", "DTSTART", "ORGANIZER"],
        &["ATTENDEE", "REQUEST-STATUS"],
    ),
    (
        "VFREEBUSY",
        "REQUEST",
        &["ATTENDEE", "DTEND", "DTSTART", "ORGANIZER"],
        &["FREEBUSY", "REQUEST-STATUS", "URL"],
    ),
    (
        "VFREEBUSY",
        "REPLY",
        &["ATTENDEE", "DTEND", "DTSTART", "ORGANIZER"],
        &[],
    ),
];

/// The properties of a minimal message.
fn minimal(name: &str, method: &str) -> String {
    let message = MESSAGES
        .iter()
        .find(|message| (message.0, message.1) == (name, method));
    let (_, _, required, _) = message.unwrap();
    let lines: String = required.iter().map(|name| line(name)).collect();
    format!("UID:1\n{lines}")
}

#[test]
fn messages_require_and_forbid_properties() {
    for &(name, method, required, forbidden) in MESSAGES {
        let lines = minimal(name, method);
        let check = |lines: &str, expected: &[String]| {
            assert_eq!(
                validate(method, &component(name, lines)),
                expected,
                "{method} {lines}"
            );
        };
        check(&lines, &[]);
        for property in required {
            let expected = format!("{name}: {property} is missing");
            check(&lines.replace(&line(property), ""), &[expected]);
        }
        for property in forbidden {
            let expected = format!("{name}: {property} is not permitted here");
            check(&format!("{lines}{}", line(property)), &[expected]);
        }
    }
}

#[test]
fn methods_are_defined_for_particular_components() {
    let check = |method: &str, name: &str, expected: &str| {
        let expected = format!("VCALENDAR: METHOD must be {expected}");
        assert_eq!(validate(method, &component(name, "UID:1")), [expected]);
    };
    check(
        "REQUEST",
        "VJOURNAL",
        "PUBLISH, ADD, or CANCEL for a VJOURNAL",
    );
    check(
        "CANCEL",
        "VFREEBUSY",
        "PUBLISH, REQUEST, or REPLY for a VFREEBUSY",
    );
    check("CREATE", "VEVENT", "one of the methods defined by RFC 5546");
}

#[test]
fn messages_have_a_method_and_a_component() {
    let source = b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nEND:VEVENT\nEND:VCALENDAR\n";
    let document = Document::parse(source).unwrap();
    let violations = document.components[0]
        .view::<Calendar>()
        .unwrap()
        .validate_message();
    assert_eq!(violations.len(), 1);
    assert_eq!(
        violations[0].to_string(),
        "line 1: VCALENDAR: METHOD is missing"
    );

    assert_eq!(
        validate("PUBLISH", ""),
        [
            "VCALENDAR: there must be at least one event, to-do, journal entry, or free/busy component"
        ],
    );
}

#[test]
fn components_belong_together() {
    let event = |method| component("VEVENT", &minimal("VEVENT", method));
    let todo = component("VTODO", &minimal("VTODO", "PUBLISH"));
    let mixed = format!("{}\n{todo}", event("PUBLISH"));
    assert_eq!(
        validate("PUBLISH", &mixed),
        ["VTODO: VTODO is not permitted here"]
    );

    let two = |method| {
        let event = event(method);
        validate(
            method,
            &format!("{event}\n{}", event.replace("UID:1", "UID:2")),
        )
    };
    assert_eq!(two("PUBLISH"), Vec::<String>::new());
    assert_eq!(
        two("REQUEST"),
        ["VEVENT: UID must be the same for every component of a message with this METHOD"]
    );
    assert_eq!(two("ADD"), ["VEVENT: VEVENT occurs more than once"]);
}

#[test]
fn alarms_are_only_sent_by_some_methods() {
    let with_alarm = |method| {
        let lines = minimal("VEVENT", method);
        validate(
            method,
            &component("VEVENT", &format!("{lines}BEGIN:VALARM\nEND:VALARM")),
        )
    };
    assert_eq!(with_alarm("REQUEST"), Vec::<String>::new());
    assert_eq!(
        with_alarm("REPLY"),
        ["VALARM: VALARM is not permitted here"]
    );
}

#[test]
fn time_zones() {
    let zone = |lines: &str| component("VTIMEZONE", &component("STANDARD", lines));
    let check = |name: &str, zone: String, expected: &[&str]| {
        let component = component(name, &minimal(name, "PUBLISH"));
        assert_eq!(
            validate("PUBLISH", &format!("{zone}\n{component}")),
            expected
        );
    };
    check("VEVENT", zone("RRULE:FREQ=YEARLY"), &[]);
    // Erratum 3932.
    check(
        "VEVENT",
        zone("RRULE:FREQ=YEARLY\nRDATE:20260101T000000"),
        &["STANDARD: RDATE cannot be combined with RRULE"],
    );
    check(
        "VFREEBUSY",
        zone(""),
        &["VTIMEZONE: VTIMEZONE is not permitted here"],
    );
}

#[test]
fn replies_have_one_attendee_unless_they_delegate() {
    let check = |attendees: &str, expected: &[&str]| {
        let lines = format!("UID:1\nORGANIZER:mailto:a@example.com\n{attendees}");
        assert_eq!(validate("REPLY", &component("VEVENT", &lines)), expected);
    };
    let other = "ATTENDEE:mailto:c@example.com";
    check(
        &format!("ATTENDEE:mailto:b@example.com\n{other}"),
        &["VEVENT: ATTENDEE occurs more than once"],
    );
    let delegator =
        "ATTENDEE;PARTSTAT=DELEGATED;DELEGATED-TO=\"mailto:c@example.com\":mailto:b@example.com";
    check(&format!("{delegator}\n{other}"), &[]);
    check(
        "ATTENDEE;PARTSTAT=DELEGATED:mailto:b@example.com",
        &["VEVENT: DELEGATED-TO is missing on ATTENDEE"],
    );
}

#[test]
fn values_depend_on_the_method() {
    let check = |method: &str, line: &str, expected: &[&str]| {
        let lines = minimal("VEVENT", method).replace("SEQUENCE:1\n", "");
        let sequence = if line.starts_with("SEQUENCE") {
            ""
        } else {
            "SEQUENCE:1\n"
        };
        let event = component("VEVENT", &format!("{lines}{sequence}{line}"));
        assert_eq!(validate(method, &event), expected);
    };
    check(
        "ADD",
        "SEQUENCE:0",
        &["VEVENT: SEQUENCE must be greater than 0"],
    );
    check("CANCEL", "SEQUENCE:0", &[]);
    check("CANCEL", "STATUS:CANCELLED", &[]);
    check(
        "CANCEL",
        "STATUS:CONFIRMED",
        &["VEVENT: STATUS must be CANCELLED if present"],
    );
    check("PUBLISH", "STATUS:CANCELLED", &[]);
    let advice = "VEVENT: STATUS should not be CANCELLED, since there is a METHOD for that";
    check("REQUEST", "STATUS:CANCELLED", &[advice]);
}

#[test]
fn failures_are_consistent() {
    let check = |statuses: &[&[&str]], expected: &[&str]| {
        let components: Vec<_> = statuses
            .iter()
            .map(|statuses| {
                let lines: String = statuses
                    .iter()
                    .map(|code| format!("REQUEST-STATUS:{code};x\n"))
                    .collect();
                component("VEVENT", &format!("{}{lines}", minimal("VEVENT", "REPLY")))
            })
            .collect();
        assert_eq!(validate("REPLY", &components.join("\n")), expected);
    };
    check(&[&["2.0", "2.8"], &["2.0"]], &[]);
    check(&[&["5.1"], &["5.3"], &[]], &[]);
    check(
        &[&["2.0", "3.1"]],
        &["VEVENT: REQUEST-STATUS must be of the same class as every other in the component"],
    );
    let inconsistent =
        "VEVENT: REQUEST-STATUS must be a failure, like those of other components in the message";
    check(&[&["2.0"], &["3.1"]], &[inconsistent]);
    // Only the least severe one is at fault.
    check(&[&["3.1"], &["5.1"], &["5.1"]], &[inconsistent]);
}

/// The examples of RFC 5546, which are obtained by `fetch-fixtures.sh`.
#[test]
#[ignore]
fn examples_from_rfc_5546() {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rfc5546");
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .expect("the fixtures have been fetched")
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    assert_eq!(paths.len(), 52);

    let mut violations = Vec::new();
    for path in paths {
        let source = std::fs::read(&path).unwrap();
        let document = Document::parse(&source).unwrap();
        for calendar in document
            .components
            .iter()
            .filter_map(|c| c.view::<Calendar>())
        {
            let new = calendar.validate_message().into_iter();
            let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
            violations.extend(
                new.filter(|v| v.level() == Level::Requirement)
                    .map(|v| format!("{name}: {v}")),
            );
        }
    }
    // These contradict the tables of the RFC itself.
    assert_eq!(
        violations,
        [
            "36: line 21: VEVENT: ORGANIZER is missing",
            "47: line 5: VTODO: ORGANIZER is missing",
            "49: line 8: VEVENT: ATTENDEE occurs more than once",
        ]
    );
}
