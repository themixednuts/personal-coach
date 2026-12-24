//! Apple Health samples as a shortcut built in Apple's Shortcuts app posts them.
//!
//! One request holds one kind of sample. Every field is a column: Shortcuts turns a list placed
//! in a text field into one line per sample, so `"value": "81.4\n81.2"` is two samples. A single
//! number or an array works too.
//!
//! ```json
//! { "type": "Weight", "value": "81.4\n81.2", "unit": "kg\nkg",
//!   "start": "2026-12-05T07:02:00+01:00\n2026-12-04T07:10:00+01:00", "source": "Scale\nScale" }
//! { "type": "Workout", "id": "…", "activity": "Running", "start": "…", "end": "…",
//!   "kcal": 312, "bpm": 141, "distance": "5.2 km", "source": "Apple Watch" }
//! ```
//!
//! A date needs its time and offset, a weight needs its unit, and a number that reads two ways
//! (`1,234`) is refused with the reason. In an optional field the value is left out instead, and
//! the report says so.

use std::collections::{BTreeMap, HashMap};

use jiff::{Timestamp, civil, fmt::rfc2822};
use serde_json::{Map, Value};

use super::{
    Batch, CLOCK_SLACK, DATE_FIX, Kind, MOST_BPM, MOST_KCAL, MOST_METRES, Readings, Refusal,
    Unreadable, WeightReading, WorkoutReading, body_weight, identifier, possible, quoted, span,
    whole, words,
};

pub const MAX_SAMPLES: usize = 1000;
const KCAL_PER_KJ: f64 = 1.0 / 4.184;
// ---- The request ----

type Read = fn(&mut Columns, Timestamp) -> Result<(Readings, Vec<Refusal>), String>;

/// What a shortcut can send, by its `type`, however that is capitalised: the fields it takes and
/// how they are read.
fn sent_kind(name: &str) -> Option<(Kind, &'static [&'static str], Read)> {
    match name.to_lowercase().as_str() {
        "weight" | "body mass" => Some((
            Kind::Weight,
            &["type", "value", "unit", "start", "source"],
            |columns, now| {
                read_weights(columns, now).map(|(read, refused)| (Readings::Weight(read), refused))
            },
        )),
        "workout" | "workouts" => Some((
            Kind::Workout,
            &[
                "type", "id", "activity", "start", "end", "kcal", "bpm", "distance", "source",
            ],
            |columns, now| {
                read_workouts(columns, now)
                    .map(|(read, refused)| (Readings::Workout(read), refused))
            },
        )),
        _ => None,
    }
}

#[derive(Clone, Debug)]
enum Cell {
    Number(f64),
    Text(String),
}

impl Cell {
    fn is_blank(&self) -> bool {
        matches!(self, Self::Text(text) if text.is_empty())
    }

    fn text(&self) -> String {
        match self {
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
        }
    }
}

fn column(name: &str, value: &Value) -> Result<Vec<Cell>, String> {
    let cell = |value: &Value| match value {
        Value::Null => Ok(Cell::Text(String::new())),
        Value::String(text) => Ok(Cell::Text(text.trim().to_owned())),
        Value::Number(number) => number
            .as_f64()
            .map(Cell::Number)
            .ok_or_else(|| format!("“{name}” has a number that's too large.")),
        _ => Err(format!("“{name}” should be text or a number.")),
    };
    match value {
        Value::String(text) => Ok(text
            .split('\n')
            .map(|line| Cell::Text(line.trim().to_owned()))
            .collect()),
        Value::Array(items) => items.iter().map(cell).collect(),
        one => Ok(vec![cell(one)?]),
    }
}

struct Columns {
    kind: Kind,
    fields: BTreeMap<String, Vec<Cell>>,
    len: usize,
    left_out: Vec<String>,
}

impl Columns {
    fn sized(&mut self, name: &str) -> Result<Option<Vec<Cell>>, String> {
        let Some(mut cells) = self.fields.remove(name) else {
            return Ok(None);
        };
        while cells.len() > self.len && cells.last().is_some_and(Cell::is_blank) {
            cells.pop();
        }
        if cells.iter().all(Cell::is_blank) {
            return Ok(None);
        }
        if cells.len() == self.len {
            return Ok(Some(cells));
        }
        Err(format!(
            "“{name}” has {} for {}, so it isn't clear which belongs to which.",
            match cells.len() {
                1 => "1 value".to_owned(),
                n => format!("{n} values"),
            },
            self.kind.count(self.len)
        ))
    }

    fn required(&mut self, name: &str) -> Result<Vec<Cell>, String> {
        self.sized(name)?
            .ok_or_else(|| format!("“{name}” is missing or empty."))
    }

    fn optional(&mut self, name: &str) -> Vec<Option<Cell>> {
        match self.sized(name) {
            Ok(Some(cells)) => cells
                .into_iter()
                .map(|cell| (!cell.is_blank()).then_some(cell))
                .collect(),
            Ok(None) => vec![None; self.len],
            Err(reason) => {
                self.left_out.push(format!("Left out: {reason}"));
                vec![None; self.len]
            }
        }
    }
}

/// Reads one request. `now` is the server's clock: a sample can't be from the future.
pub(super) fn read(body: &[u8], now: Timestamp) -> Result<Batch, Unreadable> {
    let unread = |reason: String| Unreadable { kind: None, reason };
    if body.trim_ascii().is_empty() {
        return Err(unread(
            "Nothing was sent. In the shortcut, set Method to POST and Request Body to JSON."
                .into(),
        ));
    }
    let sent: Map<String, Value> = serde_json::from_slice(body).map_err(|_| {
        unread("This isn't JSON. In the shortcut, set Request Body to JSON.".into())
    })?;

    // The iPhone's keyboard capitalises field names.
    let mut fields = BTreeMap::new();
    for (name, value) in &sent {
        let name = name.trim().to_lowercase();
        let cells = column(&name, value).map_err(unread)?;
        if fields.insert(name.clone(), cells).is_some() {
            return Err(unread(format!(
                "The field {} is there twice.",
                quoted(&name)
            )));
        }
    }

    let mut types: Vec<String> = fields
        .remove("type")
        .unwrap_or_default()
        .iter()
        .filter(|cell| !cell.is_blank())
        .map(Cell::text)
        .collect();
    types.dedup();
    let (kind, taken, read) = match types.as_slice() {
        [] => {
            return Err(unread(
                "The field “type” is missing. Send Weight or Workout.".into(),
            ));
        }
        [one] => sent_kind(one).ok_or_else(|| {
            unread(format!(
                "Personal Coach doesn't take {} from Apple Health yet, only Weight and Workout.",
                quoted(one)
            ))
        })?,
        _ => {
            return Err(unread("Send one type at a time: Weight or Workout.".into()));
        }
    };
    let unread = |reason: String| Unreadable {
        kind: Some(kind),
        reason,
    };
    if let Some(name) = fields.keys().find(|name| !taken.contains(&name.as_str())) {
        return Err(unread(format!(
            "Personal Coach doesn't know the field {}. It takes {}.",
            quoted(name),
            taken.join(", ")
        )));
    }

    // Every sample has a start, so it sets how many there are.
    let starts = fields.get("start").map_or(0, |cells| {
        cells
            .iter()
            .rposition(|cell| !cell.is_blank())
            .map_or(0, |last| last + 1)
    });
    if starts == 0 {
        return Err(unread("“start” is missing or empty.".into()));
    }
    if starts > MAX_SAMPLES {
        return Err(unread(format!(
            "That's {starts} at once. Send at most {MAX_SAMPLES}."
        )));
    }
    let mut columns = Columns {
        kind,
        fields,
        len: starts,
        left_out: Vec::new(),
    };
    let (readings, refused) = read(&mut columns, now).map_err(unread)?;
    Ok(Batch {
        kind,
        readings,
        deleted: Vec::new(),
        refused,
        left_out: columns.left_out,
    })
}

type Sorted<T> = (Vec<T>, Vec<Refusal>);

/// Splits results into readings and refusals. Two readings with the same `key` that disagree
/// are both refused: nothing says which is right.
fn sort_out<T: PartialEq, K: Eq + std::hash::Hash>(
    results: Vec<Result<T, String>>,
    key: impl Fn(&T) -> K,
    clash: &str,
) -> Sorted<T> {
    let mut same: HashMap<K, Vec<usize>> = HashMap::new();
    for (index, reading) in results.iter().enumerate() {
        if let Ok(reading) = reading {
            same.entry(key(reading)).or_default().push(index);
        }
    }
    let clashing: Vec<bool> = results
        .iter()
        .map(|reading| {
            reading.as_ref().is_ok_and(|reading| {
                same[&key(reading)]
                    .iter()
                    .any(|other| results[*other].as_ref().is_ok_and(|other| other != reading))
            })
        })
        .collect();
    let (mut readings, mut refused) = (Vec::new(), Vec::new());
    for (index, (result, clashes)) in results.into_iter().zip(clashing).enumerate() {
        match result {
            Ok(reading) if !clashes => readings.push(reading),
            Ok(_) => refused.push(Refusal {
                which: format!("Number {}", index + 1),
                reason: clash.to_owned(),
            }),
            Err(reason) => refused.push(Refusal {
                which: format!("Number {}", index + 1),
                reason,
            }),
        }
    }
    (readings, refused)
}

fn read_weights(columns: &mut Columns, now: Timestamp) -> Result<Sorted<WeightReading>, String> {
    let starts = columns.required("start")?;
    let values = columns.required("value")?;
    // "81.4 kg" carries its own unit.
    let units = columns.sized("unit")?;
    let sources = columns.optional("source");
    let results = (0..columns.len)
        .map(|i| {
            let unit = units.as_ref().map(|units| units[i].text());
            Ok(WeightReading {
                id: None,
                measured_at: date(&starts[i].text(), now)?,
                weight_tenths_lb: weight(&values[i], unit.as_deref().unwrap_or_default())?,
                source: name(sources[i].as_ref(), 120),
            })
        })
        .collect();
    // Two apps often write the same weigh-in, so the source doesn't make it another one.
    let (readings, refused) = sort_out(
        results,
        |reading: &WeightReading| reading.measured_at,
        "There are two different weights for that exact time.",
    );
    Ok((readings, refused))
}

fn read_workouts(columns: &mut Columns, now: Timestamp) -> Result<Sorted<WorkoutReading>, String> {
    let starts = columns.required("start")?;
    let ends = columns.required("end")?;
    let ids = columns.required("id")?;
    let activities = columns.required("activity")?;
    let kcals = columns.optional("kcal");
    let bpms = columns.optional("bpm");
    let distances = columns.optional("distance");
    let sources = columns.optional("source");
    let mut left_out = Vec::new();
    let mut keep = |i: usize, what: &str, read: Result<Option<u32>, String>| {
        read.unwrap_or_else(|reason| {
            left_out.push(format!("Number {} has no {what}: {reason}", i + 1));
            None
        })
    };
    let results = (0..columns.len)
        .map(|i| {
            let (started_at, ended_at) =
                span(date(&starts[i].text(), now)?, date(&ends[i].text(), now)?)?;
            Ok(WorkoutReading {
                id: identifier(&ids[i].text())?,
                activity: name(Some(&activities[i]), 80).ok_or("Its “activity” is empty.")?,
                started_at,
                ended_at,
                active_kcal: keep(i, "energy", energy(kcals[i].as_ref())),
                avg_bpm: keep(i, "heart rate", heart_rate(bpms[i].as_ref())),
                max_bpm: None,
                distance_m: keep(i, "distance", distance(distances[i].as_ref())),
                source: name(sources[i].as_ref(), 120),
            })
        })
        .collect();
    columns.left_out.append(&mut left_out);
    Ok(sort_out(
        results,
        |reading: &WorkoutReading| reading.id.clone(),
        "The same workout is there twice with different details.",
    ))
}

// ---- Values ----

fn name(cell: Option<&Cell>, max: usize) -> Option<String> {
    words(&cell?.text(), max)
}

/// A moment, only from a format that says its time and offset: ISO 8601 or RFC 2822, both of
/// which Shortcuts offers.
fn date(text: &str, now: Timestamp) -> Result<Timestamp, String> {
    if text.is_empty() {
        return Err("Its date is empty.".into());
    }
    let read = text
        .parse::<Timestamp>()
        .ok()
        .or_else(|| rfc2822::parse(text).ok().map(|zoned| zoned.timestamp()));
    let Some(at) = read else {
        let date = quoted(text);
        return Err(if text.parse::<civil::DateTime>().is_err() {
            format!("The date {date} doesn't give one exact moment. {DATE_FIX}")
        } else if text.contains(':') {
            format!("The date {date} has no time zone. {DATE_FIX}")
        } else {
            format!("The date {date} has no time. {DATE_FIX}")
        });
    };
    possible(at, text, now + CLOCK_SLACK)
}

/// Reads digits with any thousands and decimal marks. When one mark could be either, that's an
/// error, unless `point_is_decimal`: Shortcuts writes a bare number with a decimal point in
/// every region, and only numbers with a unit in the region's own style.
fn number(text: &str, point_is_decimal: bool) -> Result<f64, String> {
    let not_a_number = || format!("{} isn't a number.", quoted(text));
    let (mut groups, mut marks) = (vec![String::new()], Vec::new());
    for c in text.trim().chars() {
        match c {
            '0'..='9' => groups.last_mut().ok_or_else(not_a_number)?.push(c),
            '.' | ',' => {
                marks.push(c);
                groups.push(String::new());
            }
            '\'' | '’' => {
                marks.push(' ');
                groups.push(String::new());
            }
            c if c.is_whitespace() => {
                marks.push(' ');
                groups.push(String::new());
            }
            _ => return Err(not_a_number()),
        }
    }
    if groups.iter().any(String::is_empty) {
        return Err(not_a_number());
    }
    // Thousands: up to three digits, then exactly three each time, with one kind of mark.
    let thousands = |groups: &[String], marks: &[char]| {
        groups[0].len() <= 3
            && groups[1..].iter().all(|group| group.len() == 3)
            && marks.windows(2).all(|pair| pair[0] == pair[1])
    };
    let whole = groups.concat();
    let decimal = match marks.as_slice() {
        [] => whole.clone(),
        [.., last] => {
            let head = groups.len() - 1;
            let fraction = format!("{}.{}", groups[..head].concat(), groups[head]);
            let as_thousands = thousands(&groups, &marks);
            let as_fraction = *last != ' '
                && !marks[..head - 1].contains(last)
                && thousands(&groups[..head], &marks[..head - 1]);
            match (as_thousands, as_fraction || (head == 1 && *last != ' ')) {
                (true, false) => whole.clone(),
                (false, true) => fraction,
                (true, true) if *last == '.' && point_is_decimal => fraction,
                (true, true) if groups[0].starts_with('0') => fraction,
                (true, true) => {
                    return Err(format!(
                        "{} could mean {fraction} or {whole}.",
                        quoted(text)
                    ));
                }
                (false, false) => return Err(not_a_number()),
            }
        }
    };
    decimal.parse().map_err(|_| not_a_number())
}

/// A number and the unit written after it, if any.
fn measure(cell: &Cell) -> Result<(f64, String), String> {
    let text = match cell {
        Cell::Number(number) => return Ok((*number, String::new())),
        Cell::Text(text) => text,
    };
    let split = text.find(char::is_alphabetic).unwrap_or(text.len());
    let (digits, unit) = text.split_at(split);
    Ok((number(digits, unit.is_empty())?, unit.trim().to_owned()))
}

fn weight(value: &Cell, unit: &str) -> Result<u32, String> {
    let (amount, own) = measure(value)?;
    if !own.is_empty() && !unit.is_empty() && own != unit {
        return Err(format!(
            "The weight is in {} but its unit says {}.",
            quoted(&own),
            quoted(unit)
        ));
    }
    body_weight(amount, if own.is_empty() { unit } else { &own })
}

fn unknown_unit(unit: &str) -> String {
    format!("{} isn't a unit Personal Coach knows.", quoted(unit))
}

/// Active energy in kcal. The field is named for its unit, so a bare number is kcal.
fn energy(cell: Option<&Cell>) -> Result<Option<u32>, String> {
    let Some(cell) = cell else { return Ok(None) };
    let (amount, unit) = measure(cell)?;
    let kcal = match unit.as_str() {
        // "cal" alone could be the small calorie, a thousandth of this.
        "" | "kcal" | "Cal" | "CAL" => amount,
        "kJ" => amount * KCAL_PER_KJ,
        _ => return Err(unknown_unit(&unit)),
    };
    whole(kcal, MOST_KCAL, &cell.text())
}

/// Beats per minute. The field is named for its unit, so a bare number is bpm.
fn heart_rate(cell: Option<&Cell>) -> Result<Option<u32>, String> {
    let Some(cell) = cell else { return Ok(None) };
    let (amount, unit) = measure(cell)?;
    match unit.to_lowercase().as_str() {
        "" | "bpm" | "count/min" => whole(amount, MOST_BPM, &cell.text()),
        _ => Err(unknown_unit(&unit)),
    }
}

/// Metres. A bare number could be kilometres or miles.
fn distance(cell: Option<&Cell>) -> Result<Option<u32>, String> {
    let Some(cell) = cell else { return Ok(None) };
    let (amount, unit) = measure(cell)?;
    let metres = match unit.to_lowercase().as_str() {
        "m" => amount,
        "km" => amount * 1000.0,
        "mi" => amount * 1609.344,
        "yd" => amount * 0.9144,
        "ft" => amount * 0.3048,
        "" if amount == 0.0 => 0.0,
        "" => return Err(format!("{} has no unit.", quoted(&cell.text()))),
        _ => return Err(unknown_unit(&unit)),
    };
    whole(metres, MOST_METRES, &cell.text())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn now() -> Timestamp {
        "2026-12-22T12:00:00Z".parse().unwrap()
    }

    fn batch(body: &Value) -> Batch {
        read(body.to_string().as_bytes(), now()).unwrap()
    }

    fn unreadable(body: &Value) -> String {
        read(body.to_string().as_bytes(), now()).unwrap_err().reason
    }

    fn weights(batch: &Batch) -> Vec<(String, u32)> {
        let Readings::Weight(readings) = &batch.readings else {
            panic!("{batch:?}");
        };
        readings
            .iter()
            .map(|r| (r.measured_at.to_string(), r.weight_tenths_lb))
            .collect()
    }

    fn workouts(batch: &Batch) -> &[WorkoutReading] {
        let Readings::Workout(readings) = &batch.readings else {
            panic!("{batch:?}");
        };
        readings
    }

    #[test]
    fn reads_the_columns_a_shortcut_sends() {
        let batch = batch(&json!({
            "Type": "Weight\nWeight\nWeight",
            "Value": "81.4\n81.19999999999999\n12.5",
            "Unit": "kg\nkg\nst",
            "Start": "2026-12-05T07:02:00+01:00\n2026-12-04T07:10:00+01:00\n2026-12-03T06:00:00Z",
            "Source": "Scale\nScale\nHealth",
        }));
        assert_eq!(
            weights(&batch),
            [
                ("2026-12-05T06:02:00Z".to_owned(), 1795),
                ("2026-12-04T06:10:00Z".to_owned(), 1790),
                ("2026-12-03T06:00:00Z".to_owned(), 1750),
            ]
        );
        assert!(batch.refused.is_empty() && batch.left_out.is_empty());
    }

    #[test]
    fn a_single_sample_can_be_a_number_and_a_list_an_array() {
        let one = json!({ "type": "weight", "value": 180.5, "unit": "lb", "start": "2026-12-05T07:02:00Z" });
        assert_eq!(weights(&batch(&one))[0].1, 1805);
        let many = json!({
            "type": "Weight", "value": [81.4, "81,2"], "unit": ["kg", "kg"],
            "start": ["2026-12-05T07:02:00Z", "Fri, 04 Dec 2026 07:10:00 +0100"],
        });
        assert_eq!(weights(&batch(&many)).len(), 2);
    }

    #[test]
    fn dates_without_a_time_an_offset_or_one_meaning_are_refused() {
        for (text, reason) in [
            ("05/12/2026, 07:02", "one exact moment"),
            ("Dec 5, 2026 at 7:02\u{202f}AM", "one exact moment"),
            ("2026-12-05", "has no time."),
            ("2026-12-05T07:02:00", "has no time zone"),
            ("2027-01-05T07:02:00Z", "in the future"),
            ("0008-12-05T07:02:00Z", "before 1970"),
        ] {
            let batch =
                batch(&json!({ "type": "Weight", "value": "81.4", "unit": "kg", "start": text }));
            assert!(weights(&batch).is_empty());
            assert!(batch.refused[0].reason.contains(reason), "{batch:?}");
        }
        // The offset is part of the text, so it needn't be the server's.
        for text in ["2026-12-05T07:02:00+0530", "2026-12-05 07:02:00-08:00"] {
            assert!(date(text, now()).is_ok(), "{text}");
        }
    }

    #[test]
    fn numbers_read_in_any_region_unless_they_mean_two_things() {
        for (text, point, value) in [
            ("81.4", true, 81.4),
            ("81.646", true, 81.646),
            ("81,4", true, 81.4),
            ("0.532", false, 0.532),
            ("1,234.5", false, 1234.5),
            ("1.234,5", false, 1234.5),
            ("1\u{202f}234,5", false, 1234.5),
            ("1’234", false, 1234.0),
            ("1,234,567", false, 1_234_567.0),
            ("1234,567", false, 1234.567),
        ] {
            assert_eq!(number(text, point), Ok(value), "{text}");
        }
        assert_eq!(
            number("1,234", true).unwrap_err(),
            "“1,234” could mean 1.234 or 1234."
        );
        assert!(number("5.234", false).is_err());
        for text in ["", "-3", "1 2", "1.2.3", "1,,2", "NaN", "1e3", "12,34,5"] {
            assert!(
                number(text, true).unwrap_err().contains("isn't a number"),
                "{text}"
            );
        }
    }

    #[test]
    fn a_weight_needs_one_unit_it_knows() {
        let read = |value: &str, unit: &str| weight(&Cell::Text(value.into()), unit);
        assert_eq!(read("81.4 kg", ""), Ok(1795));
        assert_eq!(read("81,4 kg", "kg"), Ok(1795));
        assert_eq!(read("81400", "g"), Ok(1795));
        assert!(read("81.4", "").unwrap_err().contains("no unit"));
        assert!(read("81.4 kg", "lb").unwrap_err().contains("unit says"));
        assert!(
            read("81.4", "%")
                .unwrap_err()
                .contains("isn't a weight unit")
        );
        assert!(read("0", "kg").unwrap_err().contains("likely"));
        assert!(read("9000", "kg").unwrap_err().contains("likely"));
    }

    #[test]
    fn two_weights_for_one_moment_are_both_refused_but_a_copy_is_fine() {
        let same = "2026-12-05T07:02:00+01:00\n2026-12-05T06:02:00Z";
        let clash = batch(
            &json!({ "type": "Weight", "value": "81.4\n79", "unit": "kg\nkg", "start": same }),
        );
        assert!(weights(&clash).is_empty());
        assert_eq!(clash.refused.len(), 2);
        let copies = json!({
            "type": "Weight", "value": "81.4\n81.4", "unit": "kg\nkg", "start": same,
        });
        assert_eq!(weights(&batch(&copies)).len(), 2);
    }

    #[test]
    fn reads_a_workout_and_never_turns_missing_into_zero() {
        let sent = json!({
            "type": "Workout", "id": "A1", "activity": "Running", "source": "Apple Watch",
            "start": "2026-12-05T18:00:00+01:00", "end": "2026-12-05T18:45:00+01:00",
            "kcal": 412.345, "bpm": "141.6", "distance": "5,2 km",
        });
        let full = batch(&sent);
        let run = &workouts(&full)[0];
        assert_eq!(
            (run.active_kcal, run.avg_bpm, run.distance_m),
            (Some(412), Some(142), Some(5200))
        );
        let mut bare = sent.clone();
        bare["kcal"] = json!(0);
        bare["bpm"] = json!("");
        bare.as_object_mut().unwrap().remove("distance");
        let bare = batch(&bare);
        let run = &workouts(&bare)[0];
        assert_eq!(
            (run.active_kcal, run.avg_bpm, run.distance_m),
            (None, None, None)
        );
        assert!(bare.left_out.is_empty());
    }

    #[test]
    fn an_unclear_measure_is_left_out_and_the_workout_kept() {
        let sent = json!({
            "type": "Workout", "id": "A1\nA2", "activity": "Running\nWalking",
            "start": "2026-12-05T18:00:00Z\n2026-12-04T18:00:00Z",
            "end": "2026-12-05T18:45:00Z\n2026-12-04T18:45:00Z",
            "kcal": "1,234 kcal\n300 cal", "bpm": "141", "distance": "5.2\n3 km",
        });
        let batch = batch(&sent);
        assert_eq!(workouts(&batch).len(), 2);
        assert!(
            workouts(&batch)
                .iter()
                .all(|w| w.active_kcal.is_none() && w.avg_bpm.is_none())
        );
        assert_eq!(workouts(&batch)[1].distance_m, Some(3000));
        assert_eq!(batch.left_out.len(), 4, "{:?}", batch.left_out);
        assert!(batch.left_out[0].contains("“bpm” has 1 value for 2 workouts"));
    }

    #[test]
    fn a_workout_needs_its_id_and_an_end_after_its_start() {
        let sent = json!({
            "type": "Workout", "id": "A1\n\nA3", "activity": "Running\nRunning\nRunning",
            "start": "2026-12-05T18:00:00Z\n2026-12-05T18:00:00Z\n2026-12-01T18:00:00Z",
            "end": "2026-12-05T18:00:00Z\n2026-12-05T19:00:00Z\n2026-12-12T18:00:00Z",
        });
        let batch = batch(&sent);
        let reasons: Vec<&str> = batch.refused.iter().map(|r| r.reason.as_str()).collect();
        assert_eq!(reasons.len(), 3);
        assert!(reasons[0].contains("ends before") && reasons[1].contains("“id”"));
        assert!(reasons[2].contains("more than a week"));
    }

    #[test]
    fn unreadable_requests_say_what_to_change() {
        let start = "2026-12-05T07:02:00Z";
        for (body, says) in [
            (json!({}), "“type” is missing"),
            (json!([1]), "isn't JSON"),
            (
                json!({ "type": "Steps", "start": start }),
                "doesn't take “Steps”",
            ),
            (json!({ "type": "Weight\nWorkout" }), "one type at a time"),
            (json!({ "type": "Weight" }), "“start” is missing"),
            (
                json!({ "type": "Weight", "start": start }),
                "“value” is missing",
            ),
            (
                json!({ "type": "Weight", "start": start, "sorce": "x" }),
                "the field “sorce”",
            ),
            (
                json!({ "type": "Weight", "start": start, "Start": start }),
                "twice",
            ),
            (json!({ "type": "Weight", "start": {} }), "text or a number"),
            (
                json!({ "type": "Weight", "start": start, "value": "81\n82", "unit": "kg" }),
                "2 values for 1 weight,",
            ),
            (
                json!({ "type": "Weight", "start": vec![start; MAX_SAMPLES + 1] }),
                "at most 1000",
            ),
        ] {
            let reason = unreadable(&body);
            assert!(reason.contains(says), "{reason}");
        }
        assert!(
            read(b" ", now())
                .unwrap_err()
                .reason
                .contains("Nothing was sent")
        );
        assert!(
            read(b"type=Weight", now())
                .unwrap_err()
                .reason
                .contains("isn't JSON")
        );
    }
}
