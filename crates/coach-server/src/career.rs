//! Job leads: stage, next step, evidence for each requirement, and an activity log.
//! A fresh database starts with the sample leads from `seed/career-sample.json`, flagged
//! `sample`, until the owner clears them. Removing a lead only sets `deleted_at`.
//! Next steps also feed the schedule (`NextSteps`), so they show on Today and Week.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use coach_core::schedule::{
    AppAction, ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime,
};
use coach_core::sync::EntityType;
use drizzle::core::{
    asc,
    expr::{alias, count, eq, gte, in_array, is_null, lt, neq},
};
use drizzle::error::DrizzleError;
use drizzle::sqlite::prelude::SQLiteUpdateValue;
use jiff::{SignedDuration, ToSpan, civil::Date, tz::TimeZone};
use serde::{Deserialize, Deserializer, Serialize};

use crate::awake::Awake;
use crate::clock;
use crate::foods::{clean_text, today, valid_request_id};
use crate::storage::{
    CoachDb, DbResult, InsertCareerLead, InsertCareerLog, Schema, SelectCareerLead,
    SelectCareerLog, StorageError, Tx, UpdateCareerLead, now, nullable, set_nullable, time_text,
    vanished,
};
use crate::sync::touch;

type Reply = (StatusCode, String);

const SAMPLE: &str = include_str!("../seed/career-sample.json");
const MAX_EVIDENCE: usize = 30;

pub fn routes(db: CoachDb) -> Router {
    Router::new()
        .route("/", get(list).post(add))
        .route("/summary", get(summary))
        .route("/sample/clear", post(clear_samples))
        .route("/{id}", get(one).patch(update).delete(remove))
        .route("/{id}/log", post(append_log))
        .route("/{id}/done", post(complete))
        .route("/{id}/reopen", post(reopen))
        .route("/{id}/restore", post(restore))
        .with_state(db)
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Career storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your leads. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

fn not_found() -> Reply {
    (StatusCode::NOT_FOUND, "Unknown lead.".into())
}

// ---- Model ----

/// Pipeline order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Sourced,
    Applied,
    Screen,
    Interview,
    Offer,
    Closed,
}

impl Stage {
    const ALL: [Self; 6] = [
        Self::Sourced,
        Self::Applied,
        Self::Screen,
        Self::Interview,
        Self::Offer,
        Self::Closed,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Sourced => "sourced",
            Self::Applied => "applied",
            Self::Screen => "screen",
            Self::Interview => "interview",
            Self::Offer => "offer",
            Self::Closed => "closed",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Sourced => "Sourced",
            Self::Applied => "Applied",
            Self::Screen => "Screen",
            Self::Interview => "Interview",
            Self::Offer => "Offer",
            Self::Closed => "Closed",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|stage| stage.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    Strong,
    Partial,
    Gap,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contact {
    name: String,
    #[serde(default)]
    title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Evidence {
    need: String,
    #[serde(default)]
    proof: String,
    strength: Strength,
    #[serde(default)]
    guide_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NextStep {
    text: String,
    due_on: Date,
    /// `HH:MM`. A step with a time is a moment, so its day and time are read and written by the
    /// clock of the device that asks.
    #[serde(default)]
    time: Option<String>,
    /// "14:00 Chicago time", when it was written by another clock than the one that asks.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    written: Option<String>,
}

impl NextStep {
    /// Whether it is due when `other` is.
    fn same_time(&self, other: &Self) -> bool {
        (self.due_on, &self.time) == (other.due_on, &other.time)
    }

    /// The zone to keep with its time.
    fn zone(&self) -> Option<String> {
        self.time.as_ref().map(|_| clock::zone_name())
    }
}

/// When a stored step is due, by the clock of `reader`.
struct Due {
    on: Date,
    at: Option<jiff::Timestamp>,
    written: Option<String>,
}

impl Due {
    fn of(row: &SelectCareerLead, reader: &TimeZone) -> DbResult<Option<Self>> {
        let Some(due_on) = &row.next_due_on else {
            return Ok(None);
        };
        let unreadable = |error: jiff::Error| {
            DrizzleError::Other(format!("stored next step date: {error}").into())
        };
        let on: Date = due_on.parse().map_err(unreadable)?;
        let Some(time) = &row.next_time else {
            return Ok(Some(Self {
                on,
                at: None,
                written: None,
            }));
        };
        let zone = clock::zone_of(row.next_zone.as_deref());
        let time: jiff::civil::Time = time.parse().map_err(unreadable)?;
        let at = (on.to_datetime(time).to_zoned_datetime(zone.clone())).map_err(unreadable)?;
        let here = at.with_time_zone(reader.clone());
        let elsewhere = here.datetime() != at.datetime();
        Ok(Some(Self {
            on: here.date(),
            at: Some(at.timestamp()),
            written: elsewhere.then(|| {
                let name = clock::name_of(&zone);
                let place = name.rsplit('/').next().unwrap_or(&name).replace('_', " ");
                format!("{} {place} time", at.strftime("%H:%M"))
            }),
        }))
    }
}

/// Everything the owner edits on a lead.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Fields {
    company: String,
    role: String,
    location: String,
    comp: Option<String>,
    stage: Stage,
    contact: Option<Contact>,
    fit: Option<String>,
    evidence: Vec<Evidence>,
    next_step: Option<NextStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogEntry {
    at: String,
    text: String,
}

impl From<SelectCareerLog> for LogEntry {
    fn from(row: SelectCareerLog) -> Self {
        Self {
            at: clock::placed(&row.at, row.zone.as_deref()),
            text: row.text,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Lead {
    id: String,
    #[serde(flatten)]
    fields: Fields,
    /// Oldest first. Appending does not change `version`.
    log: Vec<LogEntry>,
    sample: bool,
    created_at: String,
    updated_at: String,
    deleted_at: Option<String>,
    version: u32,
}

fn to_lead(row: SelectCareerLead) -> DbResult<Lead> {
    let reader = clock::zone();
    let next_step = match (Due::of(&row, &reader)?, row.next_text) {
        (Some(due), Some(text)) => Some(NextStep {
            text,
            due_on: due.on,
            time: (due.at).map(|at| at.to_zoned_datetime(reader).strftime("%H:%M").to_string()),
            written: due.written,
        }),
        _ => None,
    };
    Ok(Lead {
        id: row.id,
        fields: Fields {
            company: row.company,
            role: row.role,
            location: row.location,
            comp: row.comp,
            stage: Stage::parse(&row.stage).unwrap_or(Stage::Sourced),
            contact: row.contact,
            fit: row.fit,
            evidence: row.evidence,
            next_step,
        },
        log: Vec::new(),
        sample: row.sample,
        created_at: row.created_at,
        updated_at: row.updated_at,
        deleted_at: row.deleted_at,
        version: row.version,
    })
}

fn find_row(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectCareerLead>> {
    tx.select(())
        .from(s.career_lead)
        .r#where(eq(s.career_lead.id, id))
        .get()
}

fn find(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<Lead>> {
    let Some(mut lead) = find_row(tx, s, id)?.map(to_lead).transpose()? else {
        return Ok(None);
    };
    let logs = s.career_log;
    let entries: Vec<SelectCareerLog> = tx
        .select(())
        .from(logs)
        .r#where(eq(logs.lead_id, id))
        .order_by((asc(logs.at), asc(logs.id)))
        .all()?;
    lead.log = entries.into_iter().map(LogEntry::from).collect();
    Ok(Some(lead))
}
/// A lead as the change feed sends it: `GET /v1/career/{id}`.
pub(crate) fn sync_record(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<serde_json::Value>> {
    find(tx, s, id)?
        .map(|lead| Ok(serde_json::to_value(lead)?))
        .transpose()
}

/// Soonest next step first; all-day steps before timed ones on the same day; leads without a
/// next step last.
fn by_next_due(left: &Lead, right: &Lead) -> std::cmp::Ordering {
    let key = |lead: &Lead| {
        (
            lead.fields.next_step.is_none(),
            lead.fields
                .next_step
                .as_ref()
                .map(|next| (next.due_on, next.time.clone())),
            lead.fields.company.to_lowercase(),
            lead.id.clone(),
        )
    };
    key(left).cmp(&key(right))
}

fn load_leads(tx: &Tx<'_>, s: Schema, include_deleted: bool) -> DbResult<Vec<Lead>> {
    let (leads_table, logs) = (s.career_lead, s.career_log);
    let rows: Vec<SelectCareerLead> = tx
        .select(())
        .from(leads_table)
        .r#where((!include_deleted).then(|| is_null(leads_table.deleted_at)))
        .all()?;
    let mut leads = rows
        .into_iter()
        .map(to_lead)
        .collect::<DbResult<Vec<_>>>()?;
    let index: HashMap<String, usize> = leads
        .iter()
        .enumerate()
        .map(|(position, lead)| (lead.id.clone(), position))
        .collect();
    let entries: Vec<SelectCareerLog> = tx
        .select(())
        .from(logs)
        .order_by((asc(logs.at), asc(logs.id)))
        .all()?;
    for entry in entries {
        if let Some(&position) = index.get(&entry.lead_id) {
            leads[position].log.push(entry.into());
        }
    }
    leads.sort_by(by_next_due);
    Ok(leads)
}
/// Distinguishes a field set to `null` from one that was left out.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn text(value: &str, max: usize, what: &str) -> Result<Option<String>, Reply> {
    clean_text(value, max).map_err(|()| invalid(format!("Shorten {what} to {max} characters.")))
}

fn required(value: &str, max: usize, what: &str) -> Result<String, Reply> {
    text(value, max, what)?.ok_or_else(|| invalid(format!("Enter {what}.")))
}

fn optional(value: Option<&str>, max: usize, what: &str) -> Result<Option<String>, Reply> {
    Ok(value
        .map(|value| text(value, max, what))
        .transpose()?
        .flatten())
}

fn valid_time(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 5
        && bytes[2] == b':'
        && value[..2].parse::<u8>().is_ok_and(|hour| hour < 24)
        && value[3..].parse::<u8>().is_ok_and(|minute| minute < 60)
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 2 || b.is_ascii_digit())
}

fn valid_guide(value: &str) -> bool {
    (value.starts_with("https://") || value.starts_with("http://"))
        && value.len() <= 500
        && !value.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn clean_contact(contact: Contact) -> Result<Option<Contact>, Reply> {
    let Some(name) = text(&contact.name, 120, "the contact's name")? else {
        return Ok(None);
    };
    Ok(Some(Contact {
        name,
        title: text(&contact.title, 120, "the contact's title")?.unwrap_or_default(),
    }))
}

fn clean_evidence(items: Vec<Evidence>) -> Result<Vec<Evidence>, Reply> {
    if items.len() > MAX_EVIDENCE {
        return Err(invalid("Keep a lead to 30 requirements."));
    }
    items
        .into_iter()
        .map(|item| {
            let guide_url = match item.guide_url.as_deref().map(str::trim) {
                None | Some("") => None,
                Some(url) if valid_guide(url) => Some(url.to_owned()),
                Some(_) => return Err(invalid("A guide link must start with https://.")),
            };
            Ok(Evidence {
                need: required(&item.need, 160, "the requirement")?,
                proof: text(&item.proof, 1000, "the proof")?.unwrap_or_default(),
                strength: item.strength,
                guide_url,
            })
        })
        .collect()
}

fn clean_next(next: NextStep) -> Result<NextStep, Reply> {
    if !(1900..=9999).contains(&next.due_on.year()) {
        return Err(invalid("Check the due date."));
    }
    let time = match next.time.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(time) if valid_time(time) => Some(time.to_owned()),
        Some(_) => return Err(invalid("Enter the time as HH:MM.")),
    };
    Ok(NextStep {
        text: required(&next.text, 300, "the next step")?,
        due_on: next.due_on,
        time,
        written: None,
    })
}

// ---- Reads ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    stage: Option<Stage>,
    #[serde(default)]
    include_deleted: bool,
}

async fn list(
    State(db): State<CoachDb>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Lead>>, Reply> {
    let mut leads = db
        .read(move |tx, s| load_leads(tx, s, query.include_deleted))
        .await
        .map_err(unavailable)?;
    if let Some(stage) = query.stage {
        leads.retain(|lead| lead.fields.stage == stage);
    }
    Ok(Json(leads))
}

async fn one(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<Json<Lead>, Reply> {
    db.read(move |tx, s| find(tx, s, &id))
        .await
        .map_err(unavailable)?
        .map(Json)
        .ok_or_else(not_found)
}

#[derive(Deserialize)]
struct SummaryQuery {
    today: Option<Date>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    today: Date,
    /// The day before, while the owner is still up after midnight. What was due then is still open
    /// and not overdue.
    evening: Option<Date>,
    /// Whether any active lead is sample data.
    sample: bool,
    counts: Counts,
    /// Every stage in pipeline order, each sorted by next step due.
    stages: Vec<StageGroup>,
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    /// Leads not closed.
    active: usize,
    overdue: usize,
    due_today: usize,
    /// Active leads with a next step due by `today` + 7 days, including overdue ones.
    due_within_7_days: usize,
    /// Requirements marked `gap` on active leads.
    gaps: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StageGroup {
    stage: Stage,
    label: &'static str,
    count: usize,
    leads: Vec<SummaryLead>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SummaryLead {
    #[serde(flatten)]
    lead: Lead,
    /// Days from `today` to the next step; negative when overdue.
    due_in_days: Option<i32>,
}

fn days_between(from: Date, to: Date) -> Option<i32> {
    from.until(to).ok().map(|span| span.get_days())
}

fn summarize(today: Date, evening: Option<Date>, leads: Vec<Lead>) -> Summary {
    let mut counts = Counts::default();
    let mut sample = false;
    let mut stages: Vec<StageGroup> = Stage::ALL
        .into_iter()
        .map(|stage| StageGroup {
            stage,
            label: stage.label(),
            count: 0,
            leads: Vec::new(),
        })
        .collect();
    for lead in leads {
        let due_in_days = lead
            .fields
            .next_step
            .as_ref()
            .and_then(|next| days_between(today, next.due_on));
        if lead.fields.stage != Stage::Closed {
            counts.active += 1;
            sample |= lead.sample;
            counts.gaps += lead
                .fields
                .evidence
                .iter()
                .filter(|item| item.strength == Strength::Gap)
                .count();
            if let Some(days) = due_in_days {
                let still_open = evening.is_some()
                    && lead.fields.next_step.as_ref().map(|next| next.due_on) == evening;
                counts.overdue += usize::from(days < 0 && !still_open);
                counts.due_today += usize::from(days == 0);
                counts.due_within_7_days += usize::from(days <= 7);
            }
        }
        let group = &mut stages[Stage::ALL
            .iter()
            .position(|stage| *stage == lead.fields.stage)
            .unwrap_or_default()];
        group.count += 1;
        group.leads.push(SummaryLead { lead, due_in_days });
    }
    Summary {
        today,
        evening,
        sample,
        counts,
        stages,
    }
}

async fn summary(
    State(db): State<CoachDb>,
    Query(query): Query<SummaryQuery>,
) -> Result<Json<Summary>, Reply> {
    let today = query.today.unwrap_or_else(today);
    let (evening, leads) = db
        .read(move |tx, s| {
            let awake = Awake::load(tx, s, today, today)?;
            let evening = awake
                .evening()
                .filter(|day| day.tomorrow().ok() == Some(today));
            Ok((evening, load_leads(tx, s, false)?))
        })
        .await
        .map_err(unavailable)?;
    Ok(Json(summarize(today, evening, leads)))
}

// ---- Add ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewLead {
    request_id: String,
    company: String,
    role: String,
    #[serde(default)]
    location: String,
    #[serde(default)]
    comp: Option<String>,
    #[serde(default)]
    stage: Option<Stage>,
    #[serde(default)]
    contact: Option<Contact>,
    #[serde(default)]
    fit: Option<String>,
    #[serde(default)]
    evidence: Vec<Evidence>,
    #[serde(default)]
    next_step: Option<NextStep>,
}

enum Saved {
    Created(Box<Lead>),
    Existing(Box<Lead>),
    Conflict,
}

fn insert_lead(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    request: Option<(&str, &str)>,
    fields: &Fields,
    sample: bool,
) -> DbResult<()> {
    let next = fields.next_step.as_ref();
    let row = InsertCareerLead::new(
        id,
        &fields.company,
        &fields.role,
        fields.stage.as_str(),
        fields.evidence.clone(),
    )
    .with_request_id(nullable(request.map(|(request_id, _)| request_id)))
    .with_request_body(nullable(request.map(|(_, body)| body)))
    .with_location(&fields.location)
    .with_comp(nullable(fields.comp.as_deref()))
    .with_fit(nullable(fields.fit.as_deref()))
    .with_next_text(nullable(next.map(|next| next.text.as_str())))
    .with_next_due_on(nullable(next.map(|next| next.due_on.to_string())))
    .with_next_time(nullable(next.and_then(|next| next.time.as_deref())))
    .with_next_zone(nullable(next.and_then(NextStep::zone)))
    .with_sample(sample);
    let leads = s.career_lead;
    match &fields.contact {
        Some(contact) => tx
            .insert(leads)
            .values([row.with_contact(contact.clone())])
            .execute()?,
        None => tx.insert(leads).values([row]).execute()?,
    };
    Ok(())
}

fn insert_log(
    tx: &Tx<'_>,
    s: Schema,
    lead_id: &str,
    request_id: Option<&str>,
    at: String,
    text: &str,
) -> DbResult<()> {
    tx.insert(s.career_log)
        .values([InsertCareerLog::new(lead_id, at, text)
            .with_request_id(nullable(request_id))
            .with_zone(clock::zone_name())])
        .execute()?;
    Ok(())
}
async fn add(State(db): State<CoachDb>, Json(input): Json<NewLead>) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let fields = Fields {
        company: required(&input.company, 120, "the company")?,
        role: required(&input.role, 160, "the role")?,
        location: text(&input.location, 120, "the location")?.unwrap_or_default(),
        comp: optional(input.comp.as_deref(), 120, "the pay")?,
        stage: input.stage.unwrap_or(Stage::Sourced),
        contact: input.contact.map(clean_contact).transpose()?.flatten(),
        fit: optional(input.fit.as_deref(), 2000, "the fit")?,
        evidence: clean_evidence(input.evidence)?,
        next_step: input.next_step.map(clean_next).transpose()?,
    };
    let body = serde_json::to_string(&fields).map_err(|error| unavailable(error.into()))?;
    let request_id = input.request_id;
    let saved = db
        .write(move |tx, s| {
            let leads = s.career_lead;
            let stored: Option<SelectCareerLead> = tx
                .select(())
                .from(leads)
                .r#where(eq(leads.request_id, &request_id))
                .get()?;
            if let Some(stored) = stored {
                if stored.request_body.as_ref() != Some(&body) {
                    return Ok(Saved::Conflict);
                }
                let lead = find(tx, s, &stored.id)?.ok_or_else(|| vanished("the receipt"))?;
                return Ok(Saved::Existing(Box::new(lead)));
            }
            let id = uuid::Uuid::new_v4().to_string();
            insert_lead(tx, s, &id, Some((&request_id, &body)), &fields, false)?;
            touch(tx, s, EntityType::CareerLead, &id)?;
            let lead = find(tx, s, &id)?.ok_or_else(|| vanished("the new lead"))?;
            Ok(Saved::Created(Box::new(lead)))
        })
        .await
        .map_err(unavailable)?;
    Ok(match saved {
        Saved::Created(lead) => (StatusCode::CREATED, Json(*lead)).into_response(),
        Saved::Existing(lead) => Json(*lead).into_response(),
        Saved::Conflict => (
            StatusCode::CONFLICT,
            "This lead was already added with different details. Reload to add another.",
        )
            .into_response(),
    })
}

// ---- Edit ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Changes {
    version: u32,
    #[serde(default)]
    company: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    location: Option<String>,
    #[serde(default, deserialize_with = "present")]
    comp: Option<Option<String>>,
    #[serde(default)]
    stage: Option<Stage>,
    #[serde(default, deserialize_with = "present")]
    contact: Option<Option<Contact>>,
    #[serde(default, deserialize_with = "present")]
    fit: Option<Option<String>>,
    #[serde(default)]
    evidence: Option<Vec<Evidence>>,
    #[serde(default, deserialize_with = "present")]
    next_step: Option<Option<NextStep>>,
}

/// A cleaned set of changes; `None` leaves a field as it is.
struct Patch {
    company: Option<String>,
    role: Option<String>,
    location: Option<String>,
    comp: Option<Option<String>>,
    stage: Option<Stage>,
    contact: Option<Option<Contact>>,
    fit: Option<Option<String>>,
    evidence: Option<Vec<Evidence>>,
    next_step: Option<Option<NextStep>>,
}

impl Patch {
    fn clean(changes: Changes) -> Result<Self, Reply> {
        Ok(Self {
            company: changes
                .company
                .map(|value| required(&value, 120, "the company"))
                .transpose()?,
            role: changes
                .role
                .map(|value| required(&value, 160, "the role"))
                .transpose()?,
            location: changes
                .location
                .map(|value| Ok(text(&value, 120, "the location")?.unwrap_or_default()))
                .transpose()?,
            comp: changes
                .comp
                .map(|value| optional(value.as_deref(), 120, "the pay"))
                .transpose()?,
            stage: changes.stage,
            contact: changes
                .contact
                .map(|value| Ok(value.map(clean_contact).transpose()?.flatten()))
                .transpose()?,
            fit: changes
                .fit
                .map(|value| optional(value.as_deref(), 2000, "the fit"))
                .transpose()?,
            evidence: changes.evidence.map(clean_evidence).transpose()?,
            next_step: changes
                .next_step
                .map(|value| value.map(clean_next).transpose())
                .transpose()?,
        })
    }

    fn apply(self, current: &Fields) -> Fields {
        let current = current.clone();
        Fields {
            company: self.company.unwrap_or(current.company),
            role: self.role.unwrap_or(current.role),
            location: self.location.unwrap_or(current.location),
            comp: self.comp.unwrap_or(current.comp),
            stage: self.stage.unwrap_or(current.stage),
            contact: self.contact.unwrap_or(current.contact),
            fit: self.fit.unwrap_or(current.fit),
            evidence: self.evidence.unwrap_or(current.evidence),
            next_step: match (self.next_step, current.next_step) {
                // The same moment, sent back by a form: it stays as it was written.
                (Some(Some(next)), Some(now)) if next.same_time(&now) => Some(NextStep {
                    text: next.text,
                    ..now
                }),
                (changed, now) => changed.unwrap_or(now),
            },
        }
    }
}

enum Edited {
    Saved(Box<Lead>),
    Stale,
    Missing,
}

/// Fails with 409 when `version` is stale, unless the lead already holds exactly the
/// requested values (a retried request that succeeded the first time). A stage change is
/// also written to the activity log.
async fn update(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(changes): Json<Changes>,
) -> Result<Json<Lead>, Reply> {
    let version = changes.version;
    let patch = Patch::clean(changes)?;
    let edited = db
        .write(move |tx, s| {
            let Some(lead) = find(tx, s, &id)?.filter(|lead| lead.deleted_at.is_none()) else {
                return Ok(Edited::Missing);
            };
            let next = patch.apply(&lead.fields);
            if next == lead.fields {
                return Ok(Edited::Saved(Box::new(lead)));
            }
            if lead.version != version {
                return Ok(Edited::Stale);
            }
            let step = next.next_step.as_ref();
            let mut changes = UpdateCareerLead::default()
                .with_company(&next.company)
                .with_role(&next.role)
                .with_location(&next.location)
                .with_comp(set_nullable(next.comp.as_deref()))
                .with_stage(next.stage.as_str())
                .with_fit(set_nullable(next.fit.as_deref()))
                .with_evidence(next.evidence.clone())
                .with_next_text(set_nullable(step.map(|step| step.text.as_str())))
                .with_version(lead.version + 1)
                .with_updated_at(now());
            let kept = lead.fields.next_step.as_ref();
            if !step
                .zip(kept)
                .is_some_and(|(step, kept)| step.same_time(kept))
            {
                changes = changes
                    .with_next_due_on(set_nullable(step.map(|step| step.due_on.to_string())))
                    .with_next_time(set_nullable(step.and_then(|step| step.time.as_deref())))
                    .with_next_zone(set_nullable(step.and_then(NextStep::zone)));
            }
            let changes = match &next.contact {
                Some(contact) => changes.with_contact(contact.clone()),
                None => changes.with_contact(SQLiteUpdateValue::Null),
            };
            let leads = s.career_lead;
            tx.update(leads)
                .set(changes)
                .r#where(eq(leads.id, &id))
                .execute()?;
            if next.stage != lead.fields.stage {
                let moved = format!(
                    "Moved from {} to {}",
                    lead.fields.stage.label(),
                    next.stage.label()
                );
                insert_log(tx, s, &id, None, now(), &moved)?;
            }
            touch(tx, s, EntityType::CareerLead, &id)?;
            let lead = find(tx, s, &id)?.ok_or_else(|| vanished("the edited lead"))?;
            Ok(Edited::Saved(Box::new(lead)))
        })
        .await
        .map_err(unavailable)?;
    match edited {
        Edited::Saved(lead) => Ok(Json(*lead)),
        Edited::Stale => Err((
            StatusCode::CONFLICT,
            "This lead changed since you opened it. Reload and try again.".into(),
        )),
        Edited::Missing => Err(not_found()),
    }
}

// ---- Activity log ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewLogEntry {
    request_id: String,
    text: String,
    /// When it happened; defaults to now.
    #[serde(default)]
    at: Option<jiff::Timestamp>,
}

enum Logged {
    Created(Box<Lead>),
    Existing(Box<Lead>),
    Conflict,
    Missing,
}

/// Appends an entry and answers with the whole lead. Retrying the same request adds nothing.
async fn append_log(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<NewLogEntry>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let entry = required(&input.text, 1000, "the note")?;
    let at = input.at.map(time_text);
    let logged = db
        .write(move |tx, s| {
            let logs = s.career_log;
            let receipt: Option<SelectCareerLog> = tx
                .select(())
                .from(logs)
                .r#where(eq(logs.request_id, &input.request_id))
                .get()?;
            if let Some(receipt) = receipt {
                if receipt.lead_id != id
                    || receipt.text != entry
                    || at.as_ref().is_some_and(|at| *at != receipt.at)
                {
                    return Ok(Logged::Conflict);
                }
                let lead = find(tx, s, &id)?.ok_or_else(|| vanished("the receipt's lead"))?;
                return Ok(Logged::Existing(Box::new(lead)));
            }
            if find_row(tx, s, &id)?.is_none_or(|lead| lead.deleted_at.is_some()) {
                return Ok(Logged::Missing);
            }
            let at = at.unwrap_or_else(now);
            insert_log(tx, s, &id, Some(&input.request_id), at, &entry)?;
            let leads = s.career_lead;
            tx.update(leads)
                .set(UpdateCareerLead::default().with_updated_at(now()))
                .r#where(eq(leads.id, &id))
                .execute()?;
            touch(tx, s, EntityType::CareerLead, &id)?;
            let lead = find(tx, s, &id)?.ok_or_else(|| vanished("the logged lead"))?;
            Ok(Logged::Created(Box::new(lead)))
        })
        .await
        .map_err(unavailable)?;
    match logged {
        Logged::Created(lead) => Ok((StatusCode::CREATED, Json(*lead)).into_response()),
        Logged::Existing(lead) => Ok(Json(*lead).into_response()),
        Logged::Conflict => Err((
            StatusCode::CONFLICT,
            "This entry was already logged with different details. Reload to add another.".into(),
        )),
        Logged::Missing => Err(not_found()),
    }
}

// ---- Finish a step ----

/// How a finished step reads in the activity log. Today shows these entries as done.
const DONE: &str = "Done: ";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StepDone {
    request_id: String,
    /// The step as the owner saw it: a newer one is never ticked off by mistake.
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StepReopened {
    /// The `requestId` the step was finished with.
    request_id: String,
    due_on: Date,
    #[serde(default)]
    time: Option<String>,
}

pub enum Step {
    Changed(SelectCareerLog),
    Stale,
    Missing,
}

fn stale_step() -> Reply {
    (
        StatusCode::CONFLICT,
        "This lead's next step changed since you opened it. Reload and try again.".into(),
    )
}

/// Logs the lead's next step as done and clears it, both or neither. `expected` is the step the
/// owner saw; the same request again changes nothing.
fn finish(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    request_id: &str,
    expected: Option<&str>,
) -> DbResult<Step> {
    let logs = s.career_log;
    let receipt = || {
        tx.select(())
            .from(logs)
            .r#where(eq(logs.request_id, request_id))
            .get()
    };
    let before: Option<SelectCareerLog> = receipt()?;
    if let Some(entry) = before {
        return Ok(if entry.lead_id == id {
            Step::Changed(entry)
        } else {
            Step::Stale
        });
    }
    let Some(lead) = find_row(tx, s, id)?.filter(|lead| lead.deleted_at.is_none()) else {
        return Ok(Step::Missing);
    };
    let Some(step) = lead
        .next_text
        .filter(|step| expected.is_none_or(|expected| expected.trim() == step))
    else {
        return Ok(Step::Stale);
    };
    insert_log(tx, s, id, Some(request_id), now(), &format!("{DONE}{step}"))?;
    set_step(tx, s, id, lead.version, None)?;
    let after: Option<SelectCareerLog> = receipt()?;
    after
        .map(Step::Changed)
        .ok_or_else(|| vanished("the finished step"))
}

/// Takes a finished step back: its log entry goes and it is next again. Never over a newer step.
fn take_back(
    tx: &Tx<'_>,
    s: Schema,
    entry: SelectCareerLog,
    due_on: Date,
    time: Option<&str>,
) -> DbResult<Step> {
    let Some(lead) = find_row(tx, s, &entry.lead_id)?.filter(|lead| lead.deleted_at.is_none())
    else {
        return Ok(Step::Missing);
    };
    let Some(text) = entry.text.strip_prefix(DONE).map(str::to_owned) else {
        return Ok(Step::Missing);
    };
    if lead.next_text.is_some() {
        return Ok(Step::Stale);
    }
    tx.delete(s.career_log)
        .r#where(eq(s.career_log.id, entry.id))
        .execute()?;
    let step = NextStep {
        text,
        due_on,
        time: time.map(str::to_owned),
        written: None,
    };
    set_step(tx, s, &entry.lead_id, lead.version, Some(&step))?;
    Ok(Step::Changed(entry))
}

fn set_step(
    tx: &Tx<'_>,
    s: Schema,
    id: &str,
    version: u32,
    step: Option<&NextStep>,
) -> DbResult<()> {
    let leads = s.career_lead;
    tx.update(leads)
        .set(
            UpdateCareerLead::default()
                .with_next_text(set_nullable(step.map(|step| step.text.as_str())))
                .with_next_due_on(set_nullable(step.map(|step| step.due_on.to_string())))
                .with_next_time(set_nullable(step.and_then(|step| step.time.as_deref())))
                .with_next_zone(set_nullable(step.and_then(NextStep::zone)))
                .with_version(version + 1)
                .with_updated_at(now()),
        )
        .r#where(eq(leads.id, id))
        .execute()?;
    touch(tx, s, EntityType::CareerLead, id)
}

/// The lead after its step changed.
async fn answer_step(db: &CoachDb, id: String, step: Step) -> Result<Json<Lead>, Reply> {
    match step {
        Step::Changed(_) => db
            .read(move |tx, s| find(tx, s, &id))
            .await
            .map_err(unavailable)?
            .map(Json)
            .ok_or_else(not_found),
        Step::Stale => Err(stale_step()),
        Step::Missing => Err(not_found()),
    }
}

async fn complete(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<StepDone>,
) -> Result<Json<Lead>, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let lead = id.clone();
    let step = db
        .write(move |tx, s| finish(tx, s, &lead, &input.request_id, Some(&input.text)))
        .await
        .map_err(unavailable)?;
    answer_step(&db, id, step).await
}

async fn reopen(
    State(db): State<CoachDb>,
    Path(id): Path<String>,
    Json(input): Json<StepReopened>,
) -> Result<Json<Lead>, Reply> {
    if input.time.as_deref().is_some_and(|time| !valid_time(time)) {
        return Err(invalid("Choose a time like 09:30."));
    }
    let lead = id.clone();
    let step = db
        .write(move |tx, s| {
            let logs = s.career_log;
            let entry: Option<SelectCareerLog> = tx
                .select(())
                .from(logs)
                .r#where((
                    eq(logs.request_id, &input.request_id),
                    eq(logs.lead_id, &lead),
                ))
                .get()?;
            match entry {
                Some(entry) => take_back(tx, s, entry, input.due_on, input.time.as_deref()),
                None => Ok(Step::Missing),
            }
        })
        .await
        .map_err(unavailable)?;
    answer_step(&db, id, step).await
}

/// A career block on the schedule: a lead's next step, or one of its finished steps.
pub enum StepBlock<'a> {
    Next(&'a str),
    Done(i64),
}

impl<'a> StepBlock<'a> {
    pub fn parse(block_id: &'a str) -> Option<Self> {
        let rest = block_id.strip_prefix("career:")?;
        Some(match rest.split_once(":done:") {
            Some((_, entry)) => Self::Done(entry.parse().ok()?),
            None => Self::Next(rest),
        })
    }

    pub fn done_id(entry: &SelectCareerLog) -> String {
        format!("career:{}:done:{}", entry.lead_id, entry.id)
    }
}

/// Checks a lead's next step off on the schedule: the step is finished, not only its block.
/// Again, after an answer that was lost, it finds the step finished today.
pub async fn check_off(db: &CoachDb, lead: String) -> Result<Step, StorageError> {
    let (start, _) = day_bounds(today())?;
    db.write(move |tx, s| {
        let request = format!("check-off:{}", uuid::Uuid::new_v4());
        let step = finish(tx, s, &lead, &request, None)?;
        if !matches!(step, Step::Stale) {
            return Ok(step);
        }
        let logs = s.career_log;
        let today: Vec<SelectCareerLog> = tx
            .select(())
            .from(logs)
            .r#where((eq(logs.lead_id, &lead), gte(logs.at, &start)))
            .order_by(asc(logs.at))
            .all()?;
        Ok(today
            .into_iter()
            .rfind(|entry| entry.text.starts_with(DONE))
            .map_or(Step::Stale, Step::Changed))
    })
    .await
}

/// Clears that check: the step is due again, on the day it was finished unless `day` says which.
pub async fn uncheck(
    db: &CoachDb,
    entry: i64,
    day: Option<Date>,
    time: Option<String>,
) -> Result<Step, StorageError> {
    db.write(move |tx, s| {
        let logs = s.career_log;
        let entry: Option<SelectCareerLog> =
            tx.select(()).from(logs).r#where(eq(logs.id, entry)).get()?;
        let Some(entry) = entry else {
            return Ok(Step::Missing);
        };
        let at: jiff::Timestamp = (entry.at.parse()).map_err(|_| vanished("the entry's time"))?;
        let day = day.unwrap_or_else(|| at.to_zoned_datetime(clock::zone()).date());
        let time = time.filter(|time| valid_time(time));
        take_back(tx, s, entry, day, time.as_deref())
    })
    .await
}

fn day_bounds(day: Date) -> Result<(String, String), StorageError> {
    let day = ScheduleDay::new(day, clock::zone())?;
    Ok((time_text(day.start), time_text(day.end)))
}

// ---- Remove ----

async fn set_deleted(db: CoachDb, id: String, deleted: bool) -> Result<StatusCode, Reply> {
    let changed = db
        .write(move |tx, s| {
            let Some(lead) = find_row(tx, s, &id)? else {
                return Ok(false);
            };
            // Removing again keeps the first removal time.
            let deleted_at = deleted.then(|| lead.deleted_at.unwrap_or_else(now));
            let leads = s.career_lead;
            tx.update(leads)
                .set(
                    UpdateCareerLead::default()
                        .with_deleted_at(set_nullable(deleted_at))
                        .with_updated_at(now()),
                )
                .r#where(eq(leads.id, &id))
                .execute()?;
            touch(tx, s, EntityType::CareerLead, &id)?;
            Ok(true)
        })
        .await
        .map_err(unavailable)?;
    if changed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(not_found())
    }
}

async fn remove(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(db, id, true).await
}

async fn restore(State(db): State<CoachDb>, Path(id): Path<String>) -> Result<StatusCode, Reply> {
    set_deleted(db, id, false).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Cleared {
    cleared: u64,
}

/// Removes every sample lead. Each one can still be restored like any other lead.
async fn clear_samples(State(db): State<CoachDb>) -> Result<Json<Cleared>, Reply> {
    db.write(|tx, s| {
        let leads = s.career_lead;
        let at = now();
        let samples: Vec<SelectCareerLead> = tx
            .select(())
            .from(leads)
            .r#where((eq(leads.sample, true), is_null(leads.deleted_at)))
            .all()?;
        for sample in &samples {
            tx.update(leads)
                .set(
                    UpdateCareerLead::default()
                        .with_deleted_at(&at)
                        .with_updated_at(&at),
                )
                .r#where(eq(leads.id, &sample.id))
                .execute()?;
            touch(tx, s, EntityType::CareerLead, &sample.id)?;
        }
        Ok(samples.len() as u64)
    })
    .await
    .map(|cleared| Json(Cleared { cleared }))
    .map_err(unavailable)
}

// ---- Sample data ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SeedLead {
    id: String,
    company: String,
    role: String,
    stage: Stage,
    comp: Option<String>,
    location: String,
    contact: Option<Contact>,
    next_step: Option<SeedNext>,
    fit: Option<String>,
    evidence: Vec<Evidence>,
    log: Vec<SeedLog>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SeedNext {
    text: String,
    day_offset: i32,
    #[serde(default)]
    time: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SeedLog {
    day_offset: i32,
    text: String,
}

/// On a database that has never held a lead, adds the sample leads with dates relative to
/// `today`. Returns how many were added.
pub async fn seed_samples(db: &CoachDb, today: Date) -> Result<usize, StorageError> {
    let zone = clock::zone();
    let mut leads = Vec::new();
    for lead in serde_json::from_str::<Vec<SeedLead>>(SAMPLE)? {
        let next_step = lead
            .next_step
            .map(|next| -> Result<NextStep, StorageError> {
                Ok(NextStep {
                    text: next.text,
                    due_on: today.checked_add(next.day_offset.days())?,
                    time: next.time,
                    written: None,
                })
            })
            .transpose()?;
        let log = lead
            .log
            .into_iter()
            .map(|entry| -> Result<(String, String), StorageError> {
                let at = today
                    .checked_add(entry.day_offset.days())?
                    .at(12, 0, 0, 0)
                    .to_zoned_datetime(zone.clone())?
                    .timestamp();
                Ok((time_text(at), entry.text))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let fields = Fields {
            company: lead.company,
            role: lead.role,
            location: lead.location,
            comp: lead.comp,
            stage: lead.stage,
            contact: lead.contact,
            fit: lead.fit,
            evidence: lead.evidence,
            next_step,
        };
        leads.push((lead.id, fields, log));
    }
    db.write(move |tx, s| {
        let any: i64 = tx
            .select(alias(count(s.career_lead.id), "leads"))
            .from(s.career_lead)
            .get()?;
        if any > 0 {
            return Ok(0);
        }
        let count = leads.len();
        for (id, fields, log) in leads {
            insert_lead(tx, s, &id, None, &fields, true)?;
            for (at, text) in log {
                insert_log(tx, s, &id, None, at, &text)?;
            }
            touch(tx, s, EntityType::CareerLead, &id)?;
        }
        Ok(count)
    })
    .await
}
// ---- Schedule ----

/// Each active lead's next step, on the day it is due.
pub struct NextSteps(pub CoachDb);

impl ScheduleSource for NextSteps {
    type Error = StorageError;

    fn id(&self) -> &'static str {
        "career"
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let day = day.clone();
        // A day begins elsewhere at most this much earlier or later.
        let around = |at: jiff::Timestamp, hours: i64| {
            time_text(
                at.checked_add(SignedDuration::from_hours(hours))
                    .unwrap_or(at),
            )
        };
        let (start, end) = (around(day.start, -26), around(day.end, 26));
        let near = [day.date.yesterday(), Ok(day.date), day.date.tomorrow()];
        let near: Vec<String> = near
            .into_iter()
            .flatten()
            .map(|day| day.to_string())
            .collect();
        type Steps = Vec<(SelectCareerLead, Due)>;
        type Finished = Vec<(SelectCareerLog, SelectCareerLead)>;
        let (leads, finished): (Steps, Finished) = self
            .0
            .read(move |tx, s| {
                let leads = s.career_lead;
                let logs = s.career_log;
                let steps: Vec<SelectCareerLead> = tx
                    .select(())
                    .from(leads)
                    .r#where((
                        is_null(leads.deleted_at),
                        neq(leads.stage, Stage::Closed.as_str()),
                        in_array(leads.next_due_on, near),
                    ))
                    .order_by((asc(leads.next_time), asc(leads.id)))
                    .all()?;
                let mut due = Vec::new();
                for lead in steps {
                    if let Some(step) = Due::of(&lead, &day.zone)?.filter(|due| due.on == day.date)
                    {
                        due.push((lead, step));
                    }
                }
                let entries: Vec<SelectCareerLog> = tx
                    .select(())
                    .from(logs)
                    .r#where((gte(logs.at, &start), lt(logs.at, &end)))
                    .order_by((asc(logs.at), asc(logs.id)))
                    .all()?;
                let mut finished = Vec::new();
                for entry in entries {
                    let on =
                        (entry.at.parse().ok()).map(|at| clock::day_of(at, entry.zone.as_deref()));
                    if on == Some(day.date)
                        && entry.text.starts_with(DONE)
                        && let Some(lead) = find_row(tx, s, &entry.lead_id)?
                            .filter(|lead| lead.deleted_at.is_none())
                    {
                        finished.push((entry, lead));
                    }
                }
                Ok((due, finished))
            })
            .await?;
        // What was finished that day, where it was finished.
        let finished = finished.into_iter().map(|(entry, lead)| {
            let step = entry.text.strip_prefix(DONE).unwrap_or(&entry.text);
            Ok(ScheduleItem {
                action: AppAction::new(
                    format!("Open {}", lead.company),
                    format!("/career?lead={}", lead.id),
                ),
                title: format!("{}: {step}", lead.company),
                reason: None,
                id: format!("{}:done:{}", lead.id, entry.id),
                workspace: "career".to_owned(),
                time: ScheduleTime::Did {
                    at: (entry.at.parse::<jiff::Timestamp>()?)
                        .to_zoned_datetime(clock::zone_of(entry.zone.as_deref()))
                        .datetime(),
                    minutes: None,
                },
                kind: ItemKind::Block,
                sample: lead.sample,
                done: true,
            })
        });
        leads
            .into_iter()
            .filter_map(|(lead, due)| Some((lead.next_text.clone()?, lead, due)))
            .map(|(step, lead, due)| -> Result<_, StorageError> {
                let time = match due.at {
                    Some(at) => ScheduleTime::Due { at },
                    None => ScheduleTime::DueOn { date: due.on },
                };
                let stage_label = Stage::parse(&lead.stage).map(Stage::label);
                let reason = match (lead.role.trim(), stage_label) {
                    ("", Some(stage)) => Some(stage.to_owned()),
                    (role, Some(stage)) => Some(format!("{role} · {stage}")),
                    (role, None) if !role.is_empty() => Some(role.to_owned()),
                    _ => None,
                };
                let reason = match (due.written, reason) {
                    (Some(written), Some(reason)) => Some(format!("{written} · {reason}")),
                    (written, reason) => written.or(reason),
                };
                Ok(ScheduleItem {
                    action: AppAction::new(
                        format!("Open {}", lead.company),
                        format!("/career?lead={}", lead.id),
                    ),
                    title: format!("{}: {step}", lead.company),
                    reason,
                    id: lead.id,
                    workspace: "career".to_owned(),
                    time,
                    kind: ItemKind::Block,
                    sample: lead.sample,
                    done: false,
                })
            })
            .chain(finished)
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use jiff::civil::date;
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::temp_db;

    async fn body(response: Response) -> (StatusCode, Value) {
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    fn reply<T: IntoResponse>(result: Result<T, Reply>) -> Response {
        match result {
            Ok(value) => value.into_response(),
            Err(reply) => reply.into_response(),
        }
    }

    async fn post_lead(db: &CoachDb, input: Value) -> (StatusCode, Value) {
        body(reply(
            add(
                State(db.clone()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn patch_lead(db: &CoachDb, id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            update(
                State(db.clone()),
                Path(id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn log(db: &CoachDb, id: &str, input: Value) -> (StatusCode, Value) {
        body(reply(
            append_log(
                State(db.clone()),
                Path(id.to_owned()),
                Json(serde_json::from_value(input).unwrap()),
            )
            .await,
        ))
        .await
    }

    async fn done(db: &CoachDb, id: &str, input: Value) -> (StatusCode, Value) {
        let input = Json(serde_json::from_value(input).unwrap());
        body(reply(
            complete(State(db.clone()), Path(id.to_owned()), input).await,
        ))
        .await
    }

    async fn undone(db: &CoachDb, id: &str, input: Value) -> (StatusCode, Value) {
        let input = Json(serde_json::from_value(input).unwrap());
        body(reply(
            reopen(State(db.clone()), Path(id.to_owned()), input).await,
        ))
        .await
    }

    async fn summary_on(db: &CoachDb, today: Date) -> Value {
        let query = SummaryQuery { today: Some(today) };
        body(reply(summary(State(db.clone()), Query(query)).await))
            .await
            .1
    }

    async fn listed(db: &CoachDb, include_deleted: bool) -> Vec<Value> {
        let query = ListQuery {
            stage: None,
            include_deleted,
        };
        let (_, value) = body(reply(list(State(db.clone()), Query(query)).await)).await;
        value.as_array().unwrap().clone()
    }

    fn ids(group: &Value) -> Vec<&str> {
        group["leads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|lead| lead["id"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn finishing_a_step_never_touches_a_newer_one_and_can_be_taken_back() {
        let (db, path) = temp_db("career-step-done");
        let step = |text: &str| json!({"text": text, "dueOn": "2026-12-21", "time": "09:30"});
        let request = |n: u8| format!("00000000-0000-4000-8000-0000000000{n:02}");
        let (_, lead) = post_lead(
            &db,
            json!({"requestId": request(1), "company": "Pretend Pots", "role": "Potter", "nextStep": step("Call")}),
        )
        .await;
        let id = lead["id"].as_str().unwrap().to_owned();

        // Another tab set a newer step: this one is out of date and changes nothing.
        let newer = json!({"version": lead["version"], "nextStep": step("Send the pot")});
        assert_eq!(patch_lead(&db, &id, newer).await.0, StatusCode::OK);
        let old = json!({"requestId": request(2), "text": "Call"});
        assert_eq!(done(&db, &id, old).await.0, StatusCode::CONFLICT);

        // Finished once, however often the same request arrives.
        let finish = json!({"requestId": request(3), "text": "Send the pot"});
        let (status, after) = done(&db, &id, finish.clone()).await;
        assert_eq!((status, &after["nextStep"]), (StatusCode::OK, &Value::Null));
        assert_eq!(done(&db, &id, finish).await.1, after);
        let entries = after["log"].as_array().unwrap();
        assert_eq!(entries.last().unwrap()["text"], "Done: Send the pot");

        // Taken back: due as before, and the entry goes.
        let undo = json!({"requestId": request(3), "dueOn": "2026-12-21", "time": "09:30"});
        let (status, back) = undone(&db, &id, undo.clone()).await;
        assert_eq!(
            (status, &back["nextStep"]),
            (StatusCode::OK, &step("Send the pot"))
        );
        assert_eq!(back["log"].as_array().unwrap().len(), entries.len() - 1);
        // Nothing left to take back.
        assert_eq!(undone(&db, &id, undo).await.0, StatusCode::NOT_FOUND);

        // Never over a step set since.
        let again = json!({"requestId": request(4), "text": "Send the pot"});
        let (_, finished) = done(&db, &id, again).await;
        let next = json!({"version": finished["version"], "nextStep": step("Ask about it")});
        assert_eq!(patch_lead(&db, &id, next).await.0, StatusCode::OK);
        let late = json!({"requestId": request(4), "dueOn": "2026-12-21"});
        assert_eq!(undone(&db, &id, late).await.0, StatusCode::CONFLICT);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn samples_seed_once_and_the_summary_counts_and_groups_them() {
        let (db, path) = temp_db("career-summary");
        let seeded = date(2026, 12, 2);
        assert_eq!(seed_samples(&db, seeded).await.unwrap(), 5);
        assert_eq!(
            seed_samples(&db, seeded).await.unwrap(),
            0,
            "only an empty table is seeded"
        );

        let today = summary_on(&db, seeded).await;
        assert_eq!(today["today"], "2026-12-02");
        assert_eq!(today["sample"], true);
        assert_eq!(
            today["counts"],
            json!({"active": 5, "overdue": 0, "dueToday": 2, "dueWithin7Days": 5, "gaps": 8})
        );
        let stages: Vec<_> = today["stages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|group| {
                (
                    group["stage"].as_str().unwrap(),
                    group["count"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            stages,
            [
                ("sourced", 1),
                ("applied", 2),
                ("screen", 1),
                ("interview", 1),
                ("offer", 0),
                ("closed", 0)
            ]
        );
        assert_eq!(
            ids(&today["stages"][1]),
            ["northwind", "tern"],
            "sorted by next due"
        );
        let northwind = &today["stages"][1]["leads"][0];
        assert_eq!(northwind["dueInDays"], 0);
        assert_eq!(
            northwind["nextStep"],
            json!({"text": "Link the prep-inventory app and its test results in a short follow-up",
                   "dueOn": "2026-12-02", "time": "10:30"})
        );
        assert_eq!(northwind["contact"]["name"], "Lena Ortiz");
        assert_eq!(northwind["evidence"][0]["strength"], "gap");
        assert_eq!(
            northwind["evidence"][0]["guideUrl"],
            "https://sqlite.org/lang_createtable.html"
        );
        assert_eq!(northwind["log"].as_array().unwrap().len(), 2);
        assert_eq!(
            northwind["log"][0]["text"], "Applied with software-trainee-resume.pdf",
            "oldest first"
        );
        assert_eq!(northwind["sample"], true);

        let later = summary_on(&db, date(2026, 12, 5)).await;
        assert_eq!(
            later["counts"],
            json!({"active": 5, "overdue": 3, "dueToday": 0, "dueWithin7Days": 5, "gaps": 8})
        );
        assert_eq!(later["stages"][0]["leads"][0]["dueInDays"], -1);
        let far = summary_on(&db, date(2026, 11, 20)).await;
        assert_eq!(far["counts"]["dueWithin7Days"], 0);

        // Closing a lead removes it from the active counts but keeps it in its group.
        let (status, _) = patch_lead(&db, "arcway", json!({"version": 1, "stage": "closed"})).await;
        assert_eq!(status, StatusCode::OK);
        let closed = summary_on(&db, seeded).await;
        assert_eq!(closed["counts"]["active"], 4);
        assert_eq!(closed["counts"]["gaps"], 6);
        assert_eq!(ids(&closed["stages"][5]), ["arcway"]);

        let (status, cleared) = body(reply(clear_samples(State(db.clone())).await)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(cleared["cleared"], 5);
        let empty = summary_on(&db, seeded).await;
        assert_eq!(empty["sample"], false);
        assert_eq!(empty["counts"]["active"], 0);
        assert_eq!(
            listed(&db, true).await.len(),
            5,
            "cleared samples are soft-deleted"
        );
        assert_eq!(
            seed_samples(&db, seeded).await.unwrap(),
            0,
            "and not re-seeded"
        );
        let (_, again) = body(reply(clear_samples(State(db.clone())).await)).await;
        assert_eq!(again["cleared"], 0);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn leads_are_idempotent_versioned_and_log_stage_moves() {
        let _held = clock::held::at("2026-12-02T09:00", "America/Chicago");
        let (db, path) = temp_db("career-crud");
        let input = json!({
            "requestId": "lead-000001",
            "company": "  Acme   Robotics ",
            "role": "PLC technician",
            "location": "On site",
            "stage": "applied",
            "contact": {"name": "Sam Lee", "title": "Hiring manager"},
            "evidence": [{"need": "Ladder logic", "proof": "Simulated start/stop", "strength": "partial",
                          "guideUrl": "https://example.com/guide"}],
            "nextStep": {"text": "Send the lab write-up", "dueOn": "2026-12-03", "time": "09:00"}
        });
        let (status, lead) = post_lead(&db, input.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(lead["company"], "Acme Robotics");
        assert_eq!(lead["stage"], "applied");
        assert!(lead["comp"].is_null());
        assert!(lead["fit"].is_null());
        assert_eq!(lead["sample"], false);
        assert_eq!(lead["version"], 1);
        assert_eq!(lead["log"], json!([]));
        let id = lead["id"].as_str().unwrap().to_owned();

        let (status, retry) = post_lead(&db, input.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(retry["id"], lead["id"]);
        let mut changed = input.clone();
        changed["role"] = json!("Controls technician");
        assert_eq!(post_lead(&db, changed).await.0, StatusCode::CONFLICT);
        assert_eq!(listed(&db, false).await.len(), 1);

        for (field, bad) in [
            ("company", json!("   ")),
            ("requestId", json!("short")),
            (
                "nextStep",
                json!({"text": "x", "dueOn": "2026-12-03", "time": "25:00"}),
            ),
            ("nextStep", json!({"text": " ", "dueOn": "2026-12-03"})),
            (
                "evidence",
                json!([{"need": "x", "strength": "gap", "guideUrl": "javascript:alert(1)"}]),
            ),
            ("contact", json!({"name": "x".repeat(121)})),
        ] {
            let mut bad_input = input.clone();
            bad_input["requestId"] = json!("lead-000099");
            bad_input[field] = bad;
            assert_eq!(
                post_lead(&db, bad_input).await.0,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{field}"
            );
        }

        let advance = json!({"version": 1, "stage": "screen",
            "nextStep": {"text": "Screening call", "dueOn": "2026-12-04", "time": "14:00"}});
        let (status, moved) = patch_lead(&db, &id, advance.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(moved["stage"], "screen");
        assert_eq!(moved["version"], 2);
        assert_eq!(moved["log"][0]["text"], "Moved from Applied to Screen");
        let (status, retried) = patch_lead(&db, &id, advance).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "a retried edit that applied succeeds"
        );
        assert_eq!(retried["version"], 2);
        assert_eq!(retried["log"].as_array().unwrap().len(), 1, "logged once");
        let (status, _) = patch_lead(&db, &id, json!({"version": 1, "comp": "$25/h"})).await;
        assert_eq!(status, StatusCode::CONFLICT);

        let (status, cleared) = patch_lead(
            &db,
            &id,
            json!({"version": 2, "nextStep": null, "comp": "$25/h"}),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(cleared["nextStep"].is_null());
        assert_eq!(cleared["comp"], "$25/h");
        assert_eq!(cleared["contact"]["name"], "Sam Lee", "omitted fields stay");
        assert_eq!(cleared["version"], 3);

        let note = json!({"requestId": "log-0000001", "text": "Called Sam, demo next week",
            "at": "2026-11-01T15:30:00Z"});
        let (status, logged) = log(&db, &id, note.clone()).await;
        assert_eq!(status, StatusCode::CREATED);
        let entries = logged["log"].as_array().unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0],
            json!({"at": "2026-11-01T09:30:00.000-06:00", "text": "Called Sam, demo next week"}),
            "entries are in time order"
        );
        assert_eq!(logged["version"], 3, "logging doesn't change the version");
        let (status, again) = log(&db, &id, note.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(again["log"].as_array().unwrap().len(), 2);
        let mut different = note;
        different["text"] = json!("Something else");
        assert_eq!(log(&db, &id, different).await.0, StatusCode::CONFLICT);
        assert_eq!(
            log(
                &db,
                "nope",
                json!({"requestId": "log-0000002", "text": "x"})
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );

        assert_eq!(
            remove(State(db.clone()), Path(id.clone())).await,
            Ok(StatusCode::NO_CONTENT)
        );
        assert!(listed(&db, false).await.is_empty());
        assert!(listed(&db, true).await[0]["deletedAt"].is_string());
        let (status, _) = patch_lead(&db, &id, json!({"version": 3, "fit": "x"})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "restore before editing");
        assert_eq!(
            log(&db, &id, json!({"requestId": "log-0000003", "text": "x"}))
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            restore(State(db.clone()), Path(id.clone())).await,
            Ok(StatusCode::NO_CONTENT)
        );
        let Json(back) = one(State(db.clone()), Path(id.clone())).await.unwrap();
        assert!(back.deleted_at.is_none());
        assert_eq!(
            remove(State(db.clone()), Path("nope".into()))
                .await
                .unwrap_err()
                .0,
            StatusCode::NOT_FOUND
        );
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
