//! Five invented leads for tests, with their dates around a day.

use jiff::ToSpan;

use super::*;

const LEADS: &str = include_str!("../../tests/fixtures/career-leads.json");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Invented {
    id: String,
    company: String,
    role: String,
    stage: Stage,
    comp: Option<String>,
    location: String,
    contact: Option<Contact>,
    next_step: Option<Next>,
    fit: Option<String>,
    evidence: Vec<Evidence>,
    log: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Next {
    text: String,
    day_offset: i32,
    #[serde(default)]
    time: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    day_offset: i32,
    text: String,
}

pub(crate) async fn add_leads(db: &CoachDb, today: Date) {
    let leads: Vec<Invented> = serde_json::from_str(LEADS).unwrap();
    db.write(move |tx, s| {
        for lead in leads {
            let fields = Fields {
                company: lead.company,
                role: lead.role,
                location: lead.location,
                comp: lead.comp,
                stage: lead.stage,
                contact: lead.contact,
                fit: lead.fit,
                evidence: lead.evidence,
                next_step: lead.next_step.map(|next| NextStep {
                    text: next.text,
                    due_on: today.saturating_add(next.day_offset.days()),
                    time: next.time,
                    written: None,
                }),
            };
            let request = format!("invented-{}", lead.id);
            insert_lead(tx, s, &lead.id, (&request, "{}"), &fields)?;
            for entry in lead.log {
                let noon = today
                    .saturating_add(entry.day_offset.days())
                    .at(12, 0, 0, 0);
                let at = noon.to_zoned_datetime(clock::zone()).unwrap().timestamp();
                insert_log(tx, s, &lead.id, None, time_text(at), &entry.text)?;
            }
            touch(tx, s, EntityType::CareerLead, &lead.id)?;
        }
        Ok(())
    })
    .await
    .unwrap();
}
