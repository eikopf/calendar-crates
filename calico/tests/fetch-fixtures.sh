#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
FIXTURES_DIR="$SCRIPT_DIR/fixtures"
TEMP_DIR="$(mktemp -d)"

cleanup() { rm -rf "$TEMP_DIR"; }
trap cleanup EXIT

echo "Fetching iCalendar test fixtures..."

# --- ical4j (Java) ---
echo "  Cloning ical4j/ical4j..."
git clone --depth 1 --filter=blob:none --sparse \
    https://github.com/ical4j/ical4j.git "$TEMP_DIR/ical4j" 2>/dev/null
(cd "$TEMP_DIR/ical4j" && git sparse-checkout set src/test/resources/samples 2>/dev/null)
mkdir -p "$FIXTURES_DIR/ical4j"
find "$TEMP_DIR/ical4j/src/test/resources/samples/valid" -name '*.ics' \
    -exec cp {} "$FIXTURES_DIR/ical4j/" \;
echo "    $(ls "$FIXTURES_DIR/ical4j/" | wc -l | tr -d ' ') files (valid only)"

# --- ical.net (C#) ---
echo "  Cloning ical-org/ical.net..."
git clone --depth 1 --filter=blob:none --sparse \
    https://github.com/ical-org/ical.net.git "$TEMP_DIR/ical.net" 2>/dev/null
(cd "$TEMP_DIR/ical.net" && git sparse-checkout set Ical.Net.Tests/Calendars 2>/dev/null)
mkdir -p "$FIXTURES_DIR/ical.net"
find "$TEMP_DIR/ical.net/Ical.Net.Tests/Calendars" -name '*.ics' \
    -exec cp {} "$FIXTURES_DIR/ical.net/" \;
echo "    $(ls "$FIXTURES_DIR/ical.net/" | wc -l | tr -d ' ') files"

# --- allenporter/ical (Python) ---
echo "  Cloning allenporter/ical..."
git clone --depth 1 --filter=blob:none --sparse \
    https://github.com/allenporter/ical.git "$TEMP_DIR/ical" 2>/dev/null
(cd "$TEMP_DIR/ical" && git sparse-checkout set tests/testdata 2>/dev/null)
mkdir -p "$FIXTURES_DIR/allenporter-ical"
find "$TEMP_DIR/ical/tests/testdata" -name '*.ics' \
    -exec cp {} "$FIXTURES_DIR/allenporter-ical/" \;
echo "    $(ls "$FIXTURES_DIR/allenporter-ical/" | wc -l | tr -d ' ') files"

# --- RFC 5546 (examples of scheduling messages) ---
echo "  Fetching RFC 5546..."
mkdir -p "$FIXTURES_DIR/rfc5546"
# Remove the page breaks and indentation, and write each example to a file of its own.
curl -sSfL https://www.rfc-editor.org/rfc/rfc5546.txt | tr -d '\f\r' | awk -v dir="$FIXTURES_DIR/rfc5546" '
    /\[Page [0-9]+\]$/ || /^RFC 5546 / || /^ *$/ { next }
    match($0, /^ +BEGIN:VCALENDAR/) {
        indent = match($0, /B/)
        file = sprintf("%s/%02d.ics", dir, count++)
        printf "" > file
    }
    file { printf "%s\r\n", substr($0, indent) >> file }
    /^ +END:VCALENDAR/ { close(file); file = "" }
'
echo "    $(ls "$FIXTURES_DIR/rfc5546/" | wc -l | tr -d ' ') files"

TOTAL=$(find "$FIXTURES_DIR" -name '*.ics' | wc -l | tr -d ' ')
echo "Done. $TOTAL total .ics files in $FIXTURES_DIR"
