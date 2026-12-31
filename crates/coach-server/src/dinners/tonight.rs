//! What was cooked and what is planned for dinner, on the schedule. A suggestion isn't a plan: only
//! what the owner settled on is there. Nobody says when dinner is, so it has no time.

use coach_core::schedule::{
    AppAction, ItemKind, ScheduleDay, ScheduleItem, ScheduleSource, ScheduleTime,
};

use super::*;

/// The source's id, and the start of its blocks' ids.
pub const SOURCE: &str = "dinner";

pub struct Tonight(pub CoachDb);

fn open_recipe(id: &str) -> Option<AppAction> {
    AppAction::new("Open recipe", format!("/food/recipes/{id}"))
}

fn recipe(tx: &Tx<'_>, s: Schema, id: &str) -> DbResult<Option<SelectRecipe>> {
    tx.select(())
        .from(s.recipe)
        .r#where((eq(s.recipe.id, id), is_null(s.recipe.deleted_at)))
        .get()
}

/// The dinner settled for a day, whether or not it was cooked since.
pub fn settled(tx: &Tx<'_>, s: Schema, day: Date) -> DbResult<Option<Dinner>> {
    let row: Option<SelectDinner> = tx
        .select(())
        .from(s.dinner)
        .r#where(eq(s.dinner.day, day.to_string()))
        .get()?;
    let Some(dinner) = row.as_ref().and_then(chosen) else {
        return Ok(None);
    };
    // A recipe that was removed since is no dinner.
    Ok(match &dinner {
        Dinner::Cook { recipe_id } | Dinner::Leftovers { recipe_id } => {
            recipe(tx, s, recipe_id)?.map(|_| dinner)
        }
        Dinner::Out => Some(dinner),
    })
}

impl ScheduleSource for Tonight {
    type Error = StorageError;

    fn id(&self) -> &'static str {
        SOURCE
    }

    async fn read(&self, day: &ScheduleDay) -> Result<Vec<ScheduleItem>, Self::Error> {
        let date = day.date;
        self.0.read(move |tx, s| items(tx, s, date)).await
    }
}

fn items(tx: &Tx<'_>, s: Schema, day: Date) -> DbResult<Vec<ScheduleItem>> {
    let item =
        |id: String, title: String, reason: Option<String>, time, done, action| ScheduleItem {
            id,
            workspace: "cooking".to_owned(),
            title,
            reason,
            time,
            kind: ItemKind::Block,
            done,
            action,
        };
    let cooks = cooks(tx, s, day)?;
    let mut items = Vec::new();
    for cook in &cooks {
        let Some(recipe) = recipe(tx, s, &cook.recipe_id)? else {
            continue;
        };
        // It counts for its day also when it was finished after midnight; then it has no time.
        let at = (cook.finished_at.as_deref())
            .and_then(|at| at.parse::<jiff::Timestamp>().ok())
            .map(|at| at.to_zoned_datetime(clock::zone_of(cook.zone.as_deref())))
            .filter(|at| at.date() == day);
        let time = at.map_or(ScheduleTime::Evening { date: day }, |at| {
            ScheduleTime::Did {
                at: at.datetime(),
                minutes: None,
            }
        });
        items.push(item(
            format!("{day}:cooked:{}", cook.id),
            recipe.name,
            Some("Cooked".to_owned()),
            time,
            true,
            open_recipe(&recipe.id),
        ));
    }
    let planned = match settled(tx, s, day)? {
        Some(Dinner::Cook { recipe_id })
            if cooks.iter().any(|cook| cook.recipe_id == recipe_id) =>
        {
            None
        }
        planned => planned,
    };
    let (title, reason, action) = match planned {
        None => return Ok(items),
        Some(Dinner::Out) => (
            "Eating out".to_owned(),
            "Dinner".to_owned(),
            AppAction::new("Log food", "/food#log-food"),
        ),
        Some(Dinner::Cook { recipe_id }) => {
            let Some(recipe) = recipe(tx, s, &recipe_id)? else {
                return Ok(items);
            };
            let reason = match recipe.total_minutes.filter(|minutes| *minutes > 0) {
                Some(minutes) => format!("Dinner, {minutes} min to make"),
                None => "Dinner".to_owned(),
            };
            (recipe.name, reason, open_recipe(&recipe_id))
        }
        Some(Dinner::Leftovers { recipe_id }) => {
            let Some(recipe) = recipe(tx, s, &recipe_id)? else {
                return Ok(items);
            };
            (
                recipe.name,
                "Dinner, leftovers".to_owned(),
                open_recipe(&recipe_id),
            )
        }
    };
    items.push(item(
        format!("{day}:dinner"),
        title,
        Some(reason),
        ScheduleTime::Evening { date: day },
        false,
        action,
    ));
    Ok(items)
}
