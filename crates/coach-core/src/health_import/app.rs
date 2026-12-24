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
//! `"test": true`. The app may add fields, so ones that aren't known are skipped. A workout's
//! GPS `route` is one of them: it is passed over while reading and never held.

use std::{collections::BTreeSet, fmt};

use jiff::Timestamp;
use serde::{
    Deserialize, Deserializer,
    de::{IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};

use super::{
    Batch, CLOCK_SLACK, Kind, Readings, Refusal, Unreadable, WeightReading, WorkoutReading,
    body_weight, identifier, possible, quoted, span, whole, words,
};

const FORMAT: &str = "open-health-export/v1";
const WEIGHT: &str = "weight_body_mass";
const WORKOUTS: &str = "workouts";

/// One request: a page of what is new since the last one that was answered with success.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    /// "Send test" was pressed. Nothing else is in it.
    pub test: bool,
    pub batches: Vec<Batch>,
    /// What came along that Personal Coach has no use for yet.
    pub unused: BTreeSet<Unused>,
}

/// Kinds the app can send that Personal Coach doesn't keep yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unused {
    HeartRate,
    RestingHeartRate,
    HeartRateVariability,
    Steps,
    ActiveEnergy,
    ExerciseMinutes,
    Sleep,
    /// One this version doesn't know by name.
    Other,
}

impl Unused {
    pub const ALL: [Self; 8] = [
        Self::HeartRate,
        Self::RestingHeartRate,
        Self::HeartRateVariability,
        Self::Steps,
        Self::ActiveEnergy,
        Self::ExerciseMinutes,
        Self::Sleep,
        Self::Other,
    ];

    /// The app's name for it in a page.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HeartRate => "heart_rate",
            Self::RestingHeartRate => "resting_heart_rate",
            Self::HeartRateVariability => "heart_rate_variability",
            Self::Steps => "step_count",
            Self::ActiveEnergy => "active_energy",
            Self::ExerciseMinutes => "apple_exercise_time",
            Self::Sleep => "sleep_analysis",
            Self::Other => "other",
        }
    }

    /// What the app's own switch for it says.
    pub fn title(self) -> &'static str {
        match self {
            Self::HeartRate => "Heart rate",
            Self::RestingHeartRate => "Resting heart rate",
            Self::HeartRateVariability => "Heart rate variability",
            Self::Steps => "Steps",
            Self::ActiveEnergy => "Active energy",
            Self::ExerciseMinutes => "Exercise minutes",
            Self::Sleep => "Sleep",
            Self::Other => "Something new",
        }
    }

    fn sent(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == name)
            .unwrap_or(Self::Other)
    }
}

// ---- The request ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Body {
    #[serde(default)]
    exported_at: Option<String>,
    #[serde(default)]
    test: bool,
    #[serde(default)]
    workouts: Vec<Record>,
    #[serde(default)]
    metrics: Vec<Series>,
    #[serde(default)]
    sleep: Vec<IgnoredAny>,
    #[serde(default)]
    deleted: Vec<Record>,
}

#[derive(Deserialize)]
struct Series {
    name: String,
    #[serde(default)]
    units: String,
    #[serde(default)]
    data: Vec<Record>,
}

/// One record, with only the fields that are read. Values keep whatever type they came with, so
/// one that is wrong costs its own record and not the page.
#[derive(Debug, Default)]
struct Record(Map<String, Value>);

const FIELDS: [&str; 11] = [
    "id",
    "type",
    "start",
    "end",
    "date",
    "qty",
    "activeKcal",
    "distanceKm",
    "avgHr",
    "maxHr",
    "source",
];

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
            if FIELDS.contains(&name.as_str()) {
                fields.insert(name, map.next_value()?);
            } else {
                map.next_value::<IgnoredAny>()?;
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

    fn moment(&self, field: &str, latest: Timestamp) -> Result<Timestamp, String> {
        let text = self.text(field).unwrap_or_default();
        if text.is_empty() {
            return Err("Its date is missing.".into());
        }
        let at = text
            .parse()
            .map_err(|_| format!("The date {} isn't one exact moment.", quoted(text)))?;
        possible(at, text, latest)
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
        let amount = self
            .0
            .get("qty")
            .and_then(Value::as_f64)
            .ok_or("It has no number.")?;
        Ok(WeightReading {
            id: Some(self.id()?),
            measured_at: self.moment("date", latest)?,
            weight_tenths_lb: body_weight(amount, units)?,
            source: self.text("source").and_then(|text| words(text, 120)),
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
            source: self.text("source").and_then(|text| words(text, 120)),
        })
    }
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
    if !body.sleep.is_empty() {
        page.unused.insert(Unused::Sleep);
    }

    let mut left_out = Vec::new();
    let mut refused = Vec::new();
    let mut workouts = Vec::new();
    for (at, sent) in body.workouts.iter().enumerate() {
        let which = sent.which("start", at);
        let read = sent.workout(latest, |what, reason| {
            left_out.push(format!("{which} has no {what}: {reason}"));
        });
        match read {
            Ok(workout) => workouts.push(workout),
            Err(reason) => refused.push(Refusal { which, reason }),
        }
    }
    page.add(Batch {
        kind: Kind::Workout,
        readings: Readings::Workout(workouts),
        deleted: Vec::new(),
        refused,
        left_out,
    });

    let mut refused = Vec::new();
    let mut weights = Vec::new();
    for series in &body.metrics {
        if series.name != WEIGHT {
            if !series.data.is_empty() {
                page.unused.insert(Unused::sent(&series.name));
            }
            continue;
        }
        for sent in &series.data {
            match sent.weight(&series.units, latest) {
                Ok(weight) => weights.push(weight),
                Err(reason) => refused.push(Refusal {
                    which: sent.which("date", weights.len() + refused.len()),
                    reason,
                }),
            }
        }
    }
    page.add(Batch {
        kind: Kind::Weight,
        readings: Readings::Weight(weights),
        deleted: Vec::new(),
        refused,
        left_out: Vec::new(),
    });

    for gone in &body.deleted {
        let kind = match gone.text("type") {
            Some(WORKOUTS) => Kind::Workout,
            Some(WEIGHT) => Kind::Weight,
            // Nothing of any other kind was kept.
            _ => continue,
        };
        let Ok(id) = gone.id() else { continue };
        match page.batches.iter_mut().find(|batch| batch.kind == kind) {
            Some(batch) => batch.deleted.push(id),
            None => page.batches.push(Batch {
                deleted: vec![id],
                ..Batch::empty(kind)
            }),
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
                Readings::Workout(_) => None,
            })
            .unwrap_or_default()
    }

    fn workouts(page: &Page) -> &[WorkoutReading] {
        page.batches
            .iter()
            .find_map(|batch| match &batch.readings {
                Readings::Workout(readings) => Some(readings.as_slice()),
                Readings::Weight(_) => None,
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
        assert_eq!(
            page.unused.iter().copied().collect::<Vec<_>>(),
            [Unused::HeartRate, Unused::Steps, Unused::Sleep]
        );
        // The heart rate sample it deletes was never kept.
        assert_eq!(page.batches.len(), 1);
        assert!(page.batches[0].refused.is_empty() && page.batches[0].left_out.is_empty());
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
        body["moods"] = json!([{ "id": "m1" }]);
        let new = json!({ "name": "vo2_max", "units": "x", "data": [{ "id": "v" }] });
        body["metrics"].as_array_mut().unwrap().push(new);
        let page = page(&body);
        assert_eq!(workouts(&page).len(), 1);
        assert!(page.batches[0].left_out.is_empty());
        assert!(page.unused.contains(&Unused::Other));
        let record: Record = serde_json::from_value(body["workouts"][0].clone()).unwrap();
        assert!(!record.0.contains_key("route"), "{record:?}");
    }

    #[test]
    fn deletions_are_read_for_the_kinds_that_are_kept() {
        let mut body = sent(json!([]), json!([]));
        body["deleted"] = json!([
            { "type": WEIGHT, "id": "d1" }, { "type": "heart_rate", "id": "d2" },
            { "type": WORKOUTS, "id": "d3" }, { "type": WEIGHT }, null,
        ]);
        let page = page(&body);
        let deleted: Vec<_> = page
            .batches
            .iter()
            .map(|batch| (batch.kind, batch.deleted.clone()))
            .collect();
        assert_eq!(
            deleted,
            [
                (Kind::Weight, vec!["D1".to_owned()]),
                (Kind::Workout, vec!["D3".to_owned()])
            ]
        );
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
