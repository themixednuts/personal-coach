use coach_core::nutrition::totals;
use coach_core::schedule::{
    AppAction, ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, local_block,
};
use coach_core::suggest::grouped;
use drizzle::core::{
    desc,
    expr::{alias, count, eq, gt, is_null, or},
};

use super::ScheduleSources;
use crate::money::Money;
use crate::storage::{CoachDb, SelectFoodLog, SelectPersonalGoal, StorageError};

struct SampleBlock {
    id: &'static str,
    start: (i8, i8),
    minutes: i64,
    title: &'static str,
    action: Option<(&'static str, &'static str)>,
}

#[cfg(test)]
struct SampleSchedule {
    source_id: &'static str,
    workspace: &'static str,
    blocks: &'static [SampleBlock],
}

#[cfg(test)]
impl ScheduleSource for SampleSchedule {
    type Error = jiff::Error;

    fn id(&self) -> &'static str {
        self.source_id
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        self.blocks
            .iter()
            .map(|block| {
                let (hour, minute) = block.start;
                Ok(ScheduleItem {
                    id: format!("{}:{}", day.date, block.id),
                    workspace: self.workspace.to_owned(),
                    title: block.title.to_owned(),
                    reason: None,
                    time: local_block(day, hour, minute, block.minutes)?,
                    kind: ItemKind::Block,
                    sample: true,
                    done: false,
                    action: block
                        .action
                        .and_then(|(label, path)| AppAction::new(label, path)),
                })
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum PreviewKind {
    Nutrition,
    Cooking,
}

struct DbPreviewSchedule {
    db: CoachDb,
    source_id: &'static str,
    workspace: &'static str,
    kind: PreviewKind,
    block: SampleBlock,
}

fn format_dollars(milliunits: i64) -> String {
    let abs_cents = (milliunits.unsigned_abs() + 5) / 10;
    let dollars = abs_cents / 100;
    let cents = abs_cents % 100;
    if cents == 0 {
        format!("${dollars}")
    } else {
        format!("${dollars}.{cents:02}")
    }
}

impl ScheduleSource for DbPreviewSchedule {
    type Error = StorageError;

    fn id(&self) -> &'static str {
        self.source_id
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let date = day.date;
        let kind = self.kind;
        let reason = self
            .db
            .read(move |tx, s| match kind {
                PreviewKind::Nutrition => {
                    let day_key = date.to_string();
                    let entries: Vec<SelectFoodLog> = tx
                        .select(())
                        .from(s.food_log)
                        .r#where(eq(s.food_log.day, day_key))
                        .order_by(desc(s.food_log.id))
                        .all()?;
                    let entries: Vec<_> = entries.into_iter().map(|row| row.payload).collect();
                    let goal = tx
                        .select(())
                        .from(s.personal_goal)
                        .r#where(eq(s.personal_goal.id, 1))
                        .get::<SelectPersonalGoal, _, _>()?
                        .map(|row| row.payload)
                        .unwrap_or_default();
                    // What is left means something once the day has food in it; before that it
                    // only repeats the target, on every day of the week.
                    if entries.is_empty() {
                        return Ok(None);
                    }
                    let [kcal, ..] = totals(&entries, &goal);
                    Ok(Some(match kcal.remaining {
                        Some(remaining) => format!("{} kcal remaining", grouped(remaining)),
                        None if entries.len() == 1 => "1 item logged".to_owned(),
                        None => format!("{} items logged", entries.len()),
                    }))
                }
                PreviewKind::Cooking => {
                    let items = s.pantry_item;
                    let (stocked,): (i64,) = tx
                        .select(alias(count(items.id), "stocked"))
                        .from(items)
                        .r#where((
                            is_null(items.deleted_at),
                            or(
                                is_null(items.quantity_milli),
                                gt(items.quantity_milli, 0i64),
                            ),
                        ))
                        .get::<(i64,), _, _>()?;
                    let stocked = stocked.unsigned_abs();
                    if stocked == 0 {
                        Ok(None)
                    } else if stocked == 1 {
                        Ok(Some("1 item in pantry".to_owned()))
                    } else {
                        Ok(Some(format!("{stocked} items in pantry")))
                    }
                }
            })
            .await?;
        let (hour, minute) = self.block.start;
        Ok(vec![ScheduleItem {
            id: format!("{}:{}", day.date, self.block.id),
            workspace: self.workspace.to_owned(),
            title: self.block.title.to_owned(),
            reason,
            time: local_block(day, hour, minute, self.block.minutes)?,
            kind: ItemKind::Block,
            sample: true,
            done: false,
            action: self
                .block
                .action
                .and_then(|(label, path)| AppAction::new(label, path)),
        }])
    }
}

/// Today's grocery check-in, with what's left in the owner's grocery categories this month
/// when the budget says so (live from ynab-rs). Not connected or unreachable: no reason, never
/// a zero.
struct BudgetPreview {
    money: Money,
    block: SampleBlock,
}

impl ScheduleSource for BudgetPreview {
    type Error = jiff::Error;

    fn id(&self) -> &'static str {
        "finance-preview"
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let left = if day.date == crate::foods::today() {
            self.money.groceries_left().await
        } else {
            None
        };
        let reason = left.map(|left| {
            if left < 0 {
                format!("{} overspent", format_dollars(left))
            } else {
                format!("{} left", format_dollars(left))
            }
        });
        let (hour, minute) = self.block.start;
        Ok(vec![ScheduleItem {
            id: format!("{}:{}", day.date, self.block.id),
            workspace: "finance".to_owned(),
            title: self.block.title.to_owned(),
            reason,
            time: local_block(day, hour, minute, self.block.minutes)?,
            kind: ItemKind::Block,
            sample: true,
            done: false,
            action: None,
        }])
    }
}

#[cfg(test)]
pub(super) fn sources() -> ScheduleSources {
    // Only areas with nothing to schedule from yet. Fitness comes from the training plan's
    // preferred days (`plan::PlannedSessions`); career from the leads' next steps
    // (`career::NextSteps`), sample leads included.
    let mut sources = ScheduleSources::default();
    sources.add(SampleSchedule {
        source_id: "nutrition-preview",
        workspace: "nutrition",
        blocks: &[SampleBlock {
            id: "lunch",
            start: (12, 30),
            minutes: 30,
            title: "Lunch: leftover lentil bowl",
            action: None,
        }],
    });
    sources.add(SampleSchedule {
        source_id: "cooking-preview",
        workspace: "cooking",
        blocks: &[SampleBlock {
            id: "dinner",
            start: (19, 0),
            minutes: 45,
            title: "Dinner",
            action: Some(("Decide dinner so prep starts by 18:45", "/#dinner")),
        }],
    });
    sources.add(SampleSchedule {
        source_id: "finance-preview",
        workspace: "finance",
        blocks: &[SampleBlock {
            id: "groceries",
            start: (21, 30),
            minutes: 10,
            title: "Grocery spend check-in",
            action: None,
        }],
    });
    sources
}

pub(super) fn sources_with_db(db: CoachDb, money: Money) -> ScheduleSources {
    let mut sources = ScheduleSources::with_db(db.clone());
    sources.add(DbPreviewSchedule {
        db: db.clone(),
        source_id: "nutrition-preview",
        workspace: "nutrition",
        kind: PreviewKind::Nutrition,
        block: SampleBlock {
            id: "lunch",
            start: (12, 30),
            minutes: 30,
            title: "Lunch: leftover lentil bowl",
            action: None,
        },
    });
    sources.add(DbPreviewSchedule {
        db: db.clone(),
        source_id: "cooking-preview",
        workspace: "cooking",
        kind: PreviewKind::Cooking,
        block: SampleBlock {
            id: "dinner",
            start: (19, 0),
            minutes: 45,
            title: "Dinner",
            action: Some(("Decide dinner so prep starts by 18:45", "/#dinner")),
        },
    });
    sources.add(BudgetPreview {
        money,
        block: SampleBlock {
            id: "groceries",
            start: (21, 30),
            minutes: 10,
            title: "Grocery spend check-in",
            action: None,
        },
    });
    sources
}
