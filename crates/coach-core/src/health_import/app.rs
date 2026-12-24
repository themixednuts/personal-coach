//! What the App Store app Actually Free Health Data sends (its README, "Receiver schema").
//!
//! ```json
//! { "schema": "open-health-export/v1", "exportedAt": "2026-12-14T15:02:11Z",
//!   "workouts": [{ "id": "…", "type": "Running", "start": "…", "end": "…", "activeKcal": 412.3,
//!                  "distanceKm": 8.04, "avgHr": 151.2, "maxHr": 176, "source": "Apple Watch" }],
//!   "metrics": [{ "name": "weight_body_mass", "units": "kg",
//!                 "data": [{ "id": "…", "date": "…", "qty": 81.4, "source": "Scale" }] }],
//!   "sleep": [], "deleted": [{ "type": "workouts", "id": "…" }] }
//! ```
//!
//! Every record has Apple Health's own `id`. "Send test" sends the same shape, empty, with
//! `"test": true`.
//!
//! The app moves past whatever is answered with success and never sends it again by itself, and an
//! error holds back every kind that comes after. So a kind Personal Coach doesn't know yet, or one
//! in a unit it doesn't know, is neither dropped nor refused: it is handed on as it came (`Held`),
//! to be read by a later version.
//!
//! Places are the exception. A workout's GPS `route`, and anything else named like a place, is
//! passed over while reading and never held.

use std::{collections::BTreeMap, fmt};

use jiff::Timestamp;
use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};
use uuid::Uuid;

use super::{
    Batch, CLOCK_SLACK, Kind, Measured, Readings, Refusal, SleepStretch, Unreadable, WeightReading,
    WorkoutReading, body_weight, identifier, possible, quoted, span, whole, words,
};

const FORMAT: &str = "open-health-export/v1";
const WEIGHT: &str = "weight_body_mass";
const WORKOUTS: &str = "workouts";
/// Beyond any day's steps, so only a mistake is refused.
const MOST: f64 = 1_000_000.0;

/// One request: a page of what is new since the last one that was answered with success.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// "Send test" was pressed. Nothing else is in it.
    pub test: bool,
    pub batches: Vec<Batch>,
    pub held: Vec<Held>,
}

/// Records of one kind that Personal Coach can't read yet, without places.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// The app's name for it.
    pub kind: String,
    pub units: String,
    pub records: Vec<HeldRecord>,
    /// Apple Health's identifiers of what was deleted there.
    pub deleted: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldRecord {
    /// `None` when it came without one.
    pub id: Option<String>,
    pub json: String,
}

/// What the app calls each kind.
fn known(name: &str) -> Option<Kind> {
    match name {
        WEIGHT => Some(Kind::Weight),
        WORKOUTS => Some(Kind::Workout),
        _ => Kind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == name && !matches!(kind, Kind::Weight | Kind::Workout)),
    }
}

/// Whether a field or a kind with this name says where someone was.
fn is_place(name: &str) -> bool {
    let name: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    ["route", "location", "coordinate", "gps", "polyline", "latl"]
        .iter()
        .any(|part| name.contains(part))
        || name.starts_with("geo")
        || [
            "lat",
            "lon",
            "lng",
            "long",
            "latitude",
            "longitude",
            "alt",
            "altitude",
            "place",
            "address",
        ]
        .contains(&name.as_str())
}

fn without_places(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|name, _| !is_place(name));
            fields.values_mut().for_each(without_places);
        }
        Value::Array(items) => items.iter_mut().for_each(without_places),
        _ => {}
    }
}

// ---- The request ----

#[derive(Default)]
struct Body {
    exported_at: Option<String>,
    test: bool,
    workouts: Vec<Record>,
    metrics: Vec<Series>,
    sleep: Vec<Record>,
    deleted: Vec<Record>,
    /// Lists and objects this version doesn't know.
    others: Vec<(String, Value)>,
}

impl<'de> Deserialize<'de> for Body {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Parts;
        impl<'de> Visitor<'de> for Parts {
            type Value = Body;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a page")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Body, A::Error> {
                let mut body = Body::default();
                while let Some(name) = map.next_key::<String>()? {
                    match name.as_str() {
                        "exportedAt" => body.exported_at = map.next_value()?,
                        "test" => body.test = map.next_value()?,
                        "workouts" => body.workouts = map.next_value()?,
                        "metrics" => body.metrics = map.next_value()?,
                        "sleep" => body.sleep = map.next_value()?,
                        "deleted" => body.deleted = map.next_value()?,
                        "schema" | "app" | "batch" => {
                            map.next_value::<IgnoredAny>()?;
                        }
                        place if is_place(place) => {
                            map.next_value::<IgnoredAny>()?;
                        }
                        _ => {
                            let mut value: Value = map.next_value()?;
                            without_places(&mut value);
                            if value.is_array() || value.is_object() {
                                body.others.push((name, value));
                            }
                        }
                    }
                }
                Ok(body)
            }
        }
        deserializer.deserialize_map(Parts)
    }
}

#[derive(Deserialize)]
struct Series {
    #[serde(default)]
    name: String,
    #[serde(default)]
    units: String,
    #[serde(default)]
    data: Vec<Record>,
}

/// One record, without places. Values keep whatever type they came with, so one that is wrong
/// costs its own record and not the page.
#[derive(Debug, Default)]
struct Record(Map<String, Value>);

impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(Fields)
    }
}

struct Fields;

/// Something that isn't an object reads as a record with nothing in it, and is refused as one.
impl<'de> Visitor<'de> for Fields {
    type Value = Record;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a record")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Record, A::Error> {
        let mut fields = Map::new();
        while let Some(name) = map.next_key::<String>()? {
            if is_place(&name) {
                map.next_value::<IgnoredAny>()?;
            } else {
                let mut value = map.next_value()?;
                without_places(&mut value);
                fields.insert(name, value);
            }
        }
        Ok(Record(fields))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Record, A::Error> {
        while seq.next_element::<IgnoredAny>()?.is_some() {}
        Ok(Record::default())
    }

    fn visit_unit<E>(self) -> Result<Record, E> {
        Ok(Record::default())
    }

    fn visit_bool<E>(self, _: bool) -> Result<Record, E> {
        Ok(Record::default())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Record, E> {
        Ok(Record::default())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Record, E> {
        Ok(Record::default())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Record, E> {
        Ok(Record::default())
    }

    fn visit_str<E>(self, _: &str) -> Result<Record, E> {
        Ok(Record::default())
    }
}

impl Record {
    fn text(&self, field: &str) -> Option<&str> {
        self.0.get(field)?.as_str()
    }

    fn id(&self) -> Result<String, String> {
        identifier(self.text("id").unwrap_or_default())
    }

    fn uuid(&self) -> Result<Uuid, String> {
        Uuid::try_parse(&self.id()?)
            .map_err(|_| "Its “id” isn't an Apple Health identifier.".into())
    }

    fn source(&self) -> Option<String> {
        words(self.text("source")?, 120)
    }

    fn date(&self, field: &str) -> Result<Timestamp, String> {
        let text = self.text(field).unwrap_or_default();
        if text.is_empty() {
            return Err("Its date is missing.".into());
        }
        text.parse()
            .map_err(|_| format!("The date {} isn't one exact moment.", quoted(text)))
    }

    fn moment(&self, field: &str, latest: Timestamp) -> Result<Timestamp, String> {
        let at = self.date(field)?;
        possible(at, self.text(field).unwrap_or_default(), latest)
    }

    /// From when until when, in whole seconds as the app sends them.
    fn stretch(&self, start: &str, latest: Timestamp) -> Result<(Timestamp, Timestamp), String> {
        let whole = |at: Timestamp| Timestamp::from_second(at.as_second()).unwrap_or(at);
        let started_at = whole(self.moment(start, latest)?);
        let ended_at = match self.0.get("end") {
            None | Some(Value::Null) => started_at,
            Some(_) => whole(self.date("end")?),
        };
        if ended_at < started_at {
            return Err("It ends before it starts.".into());
        }
        Ok((started_at, ended_at))
    }

    /// A measure Apple Health may not have. `scale` turns it into the unit that is kept.
    fn measure(&self, field: &str, scale: f64, most: f64) -> Result<Option<u32>, String> {
        match self.0.get(field) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => {
                let shown = value.to_string();
                let amount = value
                    .as_f64()
                    .ok_or_else(|| format!("{} isn't a number.", quoted(&shown)))?;
                whole(amount * scale, most, &shown)
            }
        }
    }

    fn quantity(&self) -> Result<f64, String> {
        self.0
            .get("qty")
            .and_then(Value::as_f64)
            .ok_or_else(|| "It has no number.".into())
    }

    /// How a report names it: the owner can't see the page, so its time says more than its place.
    fn which(&self, field: &str, at: usize) -> String {
        self.text(field)
            .and_then(|text| text.parse::<Timestamp>().ok())
            .map_or_else(
                || format!("Number {}", at + 1),
                |time| time.strftime("%b %-d, %Y, %H:%M UTC").to_string(),
            )
    }

    fn weight(&self, units: &str, latest: Timestamp) -> Result<WeightReading, String> {
        let amount = self.quantity()?;
        Ok(WeightReading {
            id: Some(self.id()?),
            measured_at: self.moment("date", latest)?,
            weight_tenths_lb: body_weight(amount, units)?,
            source: self.source(),
        })
    }

    /// Kept as it was measured: whether a value makes sense is for whoever reads it to say.
    fn measured(&self, latest: Timestamp) -> Result<Measured, String> {
        let amount = self.quantity()?;
        if !(0.0..=MOST).contains(&amount) {
            return Err(format!("{amount} isn't likely."));
        }
        let (started_at, ended_at) = self.stretch("date", latest)?;
        Ok(Measured {
            id: self.uuid()?,
            started_at,
            ended_at: (ended_at > started_at).then_some(ended_at),
            thousandths: (amount * 1000.0).round() as i64,
            source: self.source(),
        })
    }

    fn sleep(&self, latest: Timestamp) -> Result<SleepStretch, String> {
        let (started_at, ended_at) = self.stretch("start", latest)?;
        Ok(SleepStretch {
            id: self.uuid()?,
            started_at,
            ended_at,
            stage: self
                .text("stage")
                .and_then(|text| words(text, 40))
                .ok_or("Its “stage” is empty.")?,
            source: self.source(),
        })
    }

    fn workout(
        &self,
        latest: Timestamp,
        mut left_out: impl FnMut(&str, String),
    ) -> Result<WorkoutReading, String> {
        let (started_at, ended_at) =
            span(self.moment("start", latest)?, self.moment("end", latest)?)?;
        let id = self.id()?;
        let activity = self
            .text("type")
            .and_then(|text| words(text, 80))
            .ok_or("Its “type” is empty.")?;
        let mut keep = |what: &str, field: &str, scale: f64, most: f64| {
            self.measure(field, scale, most).unwrap_or_else(|reason| {
                left_out(what, reason);
                None
            })
        };
        Ok(WorkoutReading {
            id,
            activity,
            started_at,
            ended_at,
            active_kcal: keep("energy", "activeKcal", 1.0, super::MOST_KCAL),
            avg_bpm: keep("average heart rate", "avgHr", 1.0, super::MOST_BPM),
            max_bpm: keep("maximum heart rate", "maxHr", 1.0, super::MOST_BPM),
            distance_m: keep("distance", "distanceKm", 1000.0, super::MOST_METRES),
            source: self.source(),
        })
    }

    fn held(self) -> HeldRecord {
        HeldRecord {
            id: self.id().ok(),
            json: Value::Object(self.0).to_string(),
        }
    }
}

/// Reads every record. One that can't be read is named by `field`, its start.
fn sort_out<T>(
    records: &[Record],
    field: &str,
    mut read: impl FnMut(&Record, &str) -> Result<T, String>,
) -> (Vec<T>, Vec<Refusal>) {
    let (mut readings, mut refused) = (Vec::with_capacity(records.len()), Vec::new());
    for (at, record) in records.iter().enumerate() {
        let which = record.which(field, at);
        match read(record, &which) {
            Ok(reading) => readings.push(reading),
            Err(reason) => refused.push(Refusal { which, reason }),
        }
    }
    (readings, refused)
}

/// Reads one page. Its refusals are for good: the app doesn't send a page again once it is
/// answered with success, and a page that isn't holds back everything after it.
pub(super) fn read(format: &str, body: &[u8], now: Timestamp) -> Result<Page, Unreadable> {
    let unread = |reason: String| Unreadable { kind: None, reason };
    if format != FORMAT {
        return Err(unread(format!(
            "Personal Coach doesn't know the format {} yet, so update Personal Coach. Nothing is lost: the app sends it again.",
            quoted(format)
        )));
    }
    let body: Body = serde_json::from_slice(body)
        .map_err(|_| unread("This isn't a whole page from the app. Sync again.".into()))?;
    if body.test {
        return Ok(Page {
            test: true,
            ..Page::default()
        });
    }
    // The two clocks can differ, and a sample refused here doesn't come again.
    let latest = body
        .exported_at
        .and_then(|at| at.parse::<Timestamp>().ok())
        .map_or(now, |phone| phone.max(now))
        + CLOCK_SLACK;

    let mut page = Page::default();
    let mut left_out = Vec::new();
    let (workouts, refused) = sort_out(&body.workouts, "start", |record, which| {
        record.workout(latest, |what, reason| {
            left_out.push(format!("{which} has no {what}: {reason}"));
        })
    });
    page.add(Batch {
        readings: Readings::Workout(workouts),
        refused,
        left_out,
        ..Batch::empty(Kind::Workout)
    });
    let (sleep, refused) = sort_out(&body.sleep, "start", |record, _| record.sleep(latest));
    page.add(Batch {
        readings: Readings::Sleep(sleep),
        refused,
        ..Batch::empty(Kind::Sleep)
    });
    for series in body.metrics {
        match known(&series.name) {
            Some(Kind::Weight) => {
                let (weights, refused) = sort_out(&series.data, "date", |record, _| {
                    record.weight(&series.units, latest)
                });
                page.add(Batch {
                    readings: Readings::Weight(weights),
                    refused,
                    ..Batch::empty(Kind::Weight)
                });
            }
            Some(kind) if kind.unit() == Some(series.units.as_str()) => {
                let (measured, refused) =
                    sort_out(&series.data, "date", |record, _| record.measured(latest));
                page.add(Batch {
                    readings: Readings::Measured(measured),
                    refused,
                    ..Batch::empty(kind)
                });
            }
            _ => page.hold(&series.name, &series.units, series.data),
        }
    }
    for (name, value) in body.others {
        let records = match value {
            Value::Array(items) => items,
            one => vec![one],
        };
        let records = records.into_iter().map(|record| match record {
            Value::Object(fields) => Record(fields),
            bare => Record(Map::from_iter([("value".to_owned(), bare)])),
        });
        page.hold(&name, "", records.collect());
    }

    let mut gone: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for record in &body.deleted {
        if let (Some(name), Ok(id)) = (record.text("type"), record.id()) {
            gone.entry(name).or_default().push(id);
        }
    }
    for (name, ids) in gone {
        match known(name) {
            Some(kind) => page.batch(kind).deleted = ids,
            None if is_place(name) => {}
            None => page.held(name).deleted = ids,
        }
    }
    Ok(page)
}

impl Page {
    /// Most pages are of one kind; the others have nothing to say.
    fn add(&mut self, batch: Batch) {
        if !batch.readings.is_empty() || !batch.refused.is_empty() {
            self.batches.push(batch);
        }
    }

    fn batch(&mut self, kind: Kind) -> &mut Batch {
        let at = self.batches.iter().position(|batch| batch.kind == kind);
        let at = at.unwrap_or_else(|| {
            self.batches.push(Batch::empty(kind));
            self.batches.len() - 1
        });
        &mut self.batches[at]
    }

    fn held(&mut self, name: &str) -> &mut Held {
        let kind = words(name, 100).unwrap_or_else(|| "unnamed".into());
        let at = self.held.iter().position(|held| held.kind == kind);
        let at = at.unwrap_or_else(|| {
            self.held.push(Held {
                kind,
                ..Held::default()
            });
            self.held.len() - 1
        });
        &mut self.held[at]
    }

    fn hold(&mut self, name: &str, units: &str, records: Vec<Record>) {
        let records: Vec<HeldRecord> = records
            .into_iter()
            .filter(|record| !record.0.is_empty())
            .map(Record::held)
            .collect();
        if is_place(name) || records.is_empty() {
            return;
        }
        let held = self.held(name);
        held.units = words(units, 40).unwrap_or_default();
        held.records.extend(records);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::health_import::{Sent, read as read_any};

    /// `docs/sample-payload.json` of the app, version 1.0.0 (MIT, Elijah Murray).
    const SAMPLE: &str = include_str!("sample-payload.json");

    fn now() -> Timestamp {
        "2026-12-22T12:00:00Z".parse().unwrap()
    }

    fn page(body: &Value) -> Page {
        match read_any(body.to_string().as_bytes(), now()) {
            Ok(Sent::App(page)) => page,
            other => panic!("{other:?}"),
        }
    }

    fn sent(workouts: Value, weights: Value) -> Value {
        json!({
            "schema": FORMAT, "exportedAt": "2026-12-22T12:00:00Z",
            "app": { "name": "Actually Free Health Data", "version": "1.0.0 (1)" },
            "workouts": workouts,
            "metrics": [{ "name": WEIGHT, "units": "kg", "data": weights }],
            "sleep": [], "deleted": [],
        })
    }

    fn weights(page: &Page) -> &[WeightReading] {
        page.batches
            .iter()
            .find_map(|batch| match &batch.readings {
                Readings::Weight(readings) => Some(readings.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn workouts(page: &Page) -> &[WorkoutReading] {
        page.batches
            .iter()
            .find_map(|batch| match &batch.readings {
                Readings::Workout(readings) => Some(readings.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn reads_the_apps_own_sample() {
        let page = page(&serde_json::from_str(SAMPLE).unwrap());
        assert_eq!(
            workouts(&page),
            [WorkoutReading {
                id: "9F8E7D6C-5B4A-4392-8170-6F5E4D3C2B1A".into(),
                activity: "Running".into(),
                started_at: "2026-12-14T14:00:00Z".parse().unwrap(),
                ended_at: "2026-12-14T14:45:30Z".parse().unwrap(),
                active_kcal: Some(412),
                avg_bpm: Some(151),
                max_bpm: Some(176),
                distance_m: Some(8040),
                source: Some("Apple Watch".into()),
            }]
        );
        let kinds: Vec<Kind> = page.batches.iter().map(|batch| batch.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Workout, Kind::Sleep, Kind::HeartRate, Kind::Steps]
        );
        assert!(page.held.is_empty());
        assert!(
            page.batches
                .iter()
                .all(|batch| batch.refused.is_empty() && batch.left_out.is_empty())
        );
        assert_eq!(
            page.batches[1].readings,
            Readings::Sleep(vec![SleepStretch {
                id: "B7C8D9E0-1111-4222-8333-444455556666".parse().unwrap(),
                started_at: "2026-12-14T06:10:00Z".parse().unwrap(),
                ended_at: "2026-12-14T06:45:00Z".parse().unwrap(),
                stage: "deep".into(),
                source: Some("Apple Watch".into()),
            }])
        );
        assert_eq!(
            page.batches[2].deleted,
            ["0C6B1D0E-2F5A-4E7B-9A51-3D3E8F9B6A11"]
        );
        assert_eq!(
            page.batches[3].readings,
            Readings::Measured(vec![Measured {
                id: "A1B2C3D4-0000-4000-8000-000000000001".parse().unwrap(),
                started_at: "2026-12-14T07:00:00Z".parse().unwrap(),
                ended_at: Some("2026-12-14T07:10:00Z".parse().unwrap()),
                thousandths: 1_204_000,
                source: Some("iPhone".into()),
            }])
        );
    }

    #[test]
    fn a_test_has_nothing_in_it() {
        let mut body = sent(json!([]), json!([]));
        body["test"] = json!(true);
        assert_eq!(
            page(&body),
            Page {
                test: true,
                ..Page::default()
            }
        );
        assert_eq!(page(&sent(json!([]), json!([]))), Page::default());
    }

    #[test]
    fn a_bad_record_doesnt_cost_the_good_ones() {
        let good = json!({ "id": "a1", "date": "2026-12-20T06:02:00Z", "qty": 81.4 });
        let with = |field: &str, value: Value| {
            let mut record = good.clone();
            record[field] = value;
            record
        };
        let page = page(&sent(
            json!([]),
            json!([
                good,
                null,
                "x",
                7,
                [1, { "a": 2 }],
                with("id", json!("")),
                with("date", json!("yesterday")),
                with("date", json!("2031-01-01T00:00:00Z")),
                with("qty", json!("81.4")),
                with("qty", json!(0)),
                with("id", json!("a2")),
            ]),
        ));
        let ids: Vec<_> = weights(&page).iter().map(|w| w.id.as_deref()).collect();
        assert_eq!(ids, [Some("A1"), Some("A2")]);
        let refused = &page.batches[0].refused;
        assert_eq!(refused.len(), 9);
        assert_eq!(refused[0].which, "Number 2");
        assert_eq!(refused[8].which, "Dec 20, 2026, 06:02 UTC");
        assert!(refused[8].reason.contains("likely"), "{refused:?}");
    }

    #[test]
    fn missing_measures_stay_missing_and_odd_ones_are_left_out() {
        let bare = json!({
            "id": "b1", "type": "Yoga", "durationMin": 30,
            "start": "2026-12-20T06:00:00Z", "end": "2026-12-20T06:30:00Z",
        });
        let mut odd = bare.clone();
        odd["id"] = json!("b2");
        odd["maxHr"] = json!(900);
        odd["avgHr"] = json!("fast");
        odd["distanceKm"] = json!(0);
        let page = page(&sent(json!([bare, odd]), json!([])));
        for workout in workouts(&page) {
            assert_eq!(
                (
                    workout.active_kcal,
                    workout.avg_bpm,
                    workout.max_bpm,
                    workout.distance_m
                ),
                (None, None, None, None)
            );
        }
        let left_out = &page.batches[0].left_out;
        assert_eq!(left_out.len(), 2, "{left_out:?}");
        assert!(left_out[1].starts_with("Dec 20, 2026, 06:00 UTC has no maximum heart rate:"));
    }

    #[test]
    fn a_route_is_passed_over_and_new_fields_do_no_harm() {
        let mut body = sent(
            json!([{
                "id": "c1", "type": "Running", "indoor": false,
                "start": "2026-12-20T06:00:00Z", "end": "2026-12-20T06:30:00Z",
                "route": [{ "t": "2026-12-20T06:00:01Z", "lat": 1.5, "lon": 2.5 }],
            }]),
            json!([]),
        );
        let read = page(&body);
        assert_eq!(workouts(&read).len(), 1);
        assert!(read.batches[0].left_out.is_empty());
        let record: Record = serde_json::from_value(body["workouts"][0].take()).unwrap();
        assert!(!record.0.contains_key("route"), "{record:?}");
    }

    #[test]
    fn a_kind_from_a_later_version_is_held_as_it_came_without_places() {
        let mut body = sent(json!([]), json!([]));
        body["metrics"] = json!([
            { "name": "vo2_max", "units": "mL/kg/min", "data": [
                { "id": "v1", "date": "2026-12-20T06:00:00Z", "qty": 41.2,
                  "extra": { "test": "walk", "lat": 1.5 }, "location": [1.5, 2.5] },
                { "date": "2026-12-20T07:00:00Z", "qty": 41.3 },
            ] },
            // A kind it knows, in a unit it doesn't.
            { "name": "heart_rate", "units": "Hz", "data": [{ "id": "h1", "qty": 1.1 }] },
            { "name": "workout_routes", "units": "", "data": [{ "id": "r1", "points": [1.5] }] },
        ]);
        body["moods"] = json!([{ "id": "m1", "label": "calm" }]);
        body["routes"] = json!([{ "id": "r1", "points": [1.5] }]);
        body["timeZone"] = json!("Europe/Lisbon");
        body["deleted"] = json!([{ "type": "vo2_max", "id": "v0" }]);
        let page = page(&body);
        assert!(page.batches.is_empty());
        let held: Vec<_> = page
            .held
            .iter()
            .map(|held| (held.kind.as_str(), held.units.as_str(), held.records.len()))
            .collect();
        assert_eq!(
            held,
            [
                ("vo2_max", "mL/kg/min", 2),
                ("heart_rate", "Hz", 1),
                ("moods", "", 1)
            ]
        );
        assert_eq!(page.held[0].deleted, ["V0"]);
        assert_eq!(page.held[0].records[1].id, None);
        let record: Value = serde_json::from_str(&page.held[0].records[0].json).unwrap();
        assert_eq!(
            record,
            json!({ "id": "v1", "date": "2026-12-20T06:00:00Z", "qty": 41.2,
                    "extra": { "test": "walk" } })
        );
    }

    #[test]
    fn measures_are_kept_as_they_came_and_only_mistakes_are_refused() {
        let id = |n: u32| format!("5E3B7F42-0000-4000-8000-{n:012}");
        let at = "2026-12-20T06:00:00Z";
        let mut body = sent(json!([]), json!([]));
        body["metrics"] = json!([{ "name": "active_energy", "units": "kcal", "data": [
            { "id": id(1), "date": at, "end": "2026-12-20T06:01:00Z", "qty": 0.123 },
            { "id": id(2), "date": at, "end": at, "qty": 0 },
            { "id": id(3), "date": at, "end": "2026-12-20T05:00:00Z", "qty": 1 },
            { "id": id(4), "date": at, "qty": -1 },
            { "id": "five", "date": at, "qty": 1 },
            { "id": id(6), "date": "2031-01-01T00:00:00Z", "qty": 1 },
            { "id": id(7), "date": at },
        ] }]);
        body["sleep"] = json!([
            { "id": id(8), "start": "2026-12-19T23:00:00Z", "end": at, "stage": "snoring" },
            { "id": id(10), "start": "2026-12-20T05:59:59.2Z", "end": "2026-12-20T05:59:59.9Z",
              "stage": "awake" },
            { "id": id(9), "start": "2026-12-19T23:00:00Z", "end": at },
        ]);
        let page = page(&body);
        let Readings::Sleep(sleep) = &page.batches[0].readings else {
            panic!()
        };
        assert_eq!(sleep[0].stage, "snoring");
        assert_eq!(sleep[1].started_at, sleep[1].ended_at);
        assert_eq!((sleep.len(), page.batches[0].refused.len()), (2, 1));
        let Readings::Measured(energy) = &page.batches[1].readings else {
            panic!()
        };
        let kept: Vec<_> = energy
            .iter()
            .map(|one| (one.thousandths, one.ended_at.is_some()))
            .collect();
        assert_eq!(kept, [(123, true), (0, false)]);
        assert_eq!(page.batches[1].refused.len(), 5);
    }

    #[test]
    fn deletions_are_read_for_every_kind() {
        let mut body = sent(json!([]), json!([]));
        body["deleted"] = json!([
            { "type": WEIGHT, "id": "d1" }, { "type": "heart_rate", "id": "d2" },
            { "type": WORKOUTS, "id": "d3" }, { "type": WEIGHT }, null,
            { "type": "workout_routes", "id": "d4" },
        ]);
        let page = page(&body);
        let deleted: Vec<_> = page
            .batches
            .iter()
            .map(|batch| (batch.kind, batch.deleted.join(" ")))
            .collect();
        assert_eq!(
            deleted,
            [
                (Kind::HeartRate, "D2".to_owned()),
                (Kind::Weight, "D1".to_owned()),
                (Kind::Workout, "D3".to_owned())
            ]
        );
        assert!(page.held.is_empty());
    }

    #[test]
    fn a_phone_ahead_of_the_server_loses_nothing() {
        let ahead = json!([{ "id": "e1", "date": "2026-12-22T12:20:00Z", "qty": 81.4 }]);
        let mut body = sent(json!([]), ahead);
        body["exportedAt"] = json!("2026-12-22T12:21:00Z");
        assert_eq!(weights(&page(&body)).len(), 1);
        body["exportedAt"] = json!("2026-12-22T12:00:00Z");
        assert!(weights(&page(&body)).is_empty());
    }

    #[test]
    fn a_page_that_cant_be_read_says_so() {
        let reason = |body: Value| {
            read_any(body.to_string().as_bytes(), now())
                .unwrap_err()
                .reason
        };
        let mut newer = sent(json!([]), json!([]));
        newer["schema"] = json!("open-health-export/v2");
        assert!(reason(newer).contains("update Personal Coach"));
        let mut odd = sent(json!([]), json!([]));
        odd["workouts"] = json!("none");
        assert!(reason(odd).contains("isn't a whole page"));
        let whole = sent(json!([]), json!([])).to_string();
        assert!(read_any(&whole.as_bytes()[..whole.len() / 2], now()).is_err());
    }
}
