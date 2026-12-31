//! `GET /v1/eat-now`: what the owner can eat right now, from what is here and what is left of the
//! day since they got up: leftovers, food that is ready, their own shakes, and something quick to
//! make. The rules live in `coach_core::eat_now`. Nothing is logged by reading it: leftovers and
//! ready food go through `POST /v1/pantry/{id}/eat`, a shake through its own log.

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use coach_core::amounts::Usda;
use coach_core::eat_now::{
    AFTER_WORKOUT_HOURS, Now, Offer, QUICK_MINUTES, Ready, Way, order, ready, why,
};
use coach_core::food::{Nutrients, ProductData};
use coach_core::nutrition::{FoodEntry, FoodSource, Nutrient};
use coach_core::suggest::{Meal, NutritionBasis, Pantry, Request, suggest};
use coach_core::{dinners::LEFTOVER_DAYS, foods};
use drizzle::core::expr::{eq, gte, is_not_null, is_null};
use jiff::{SignedDuration, civil::Date};
use serde::Serialize;

use crate::awake::Awake;
use crate::clock;
use crate::pantry::stock::Products;
use crate::recipes::store::image_url;
use crate::recipes::suggest::load;
use crate::storage::{
    CoachDb, DbResult, Schema, SelectCook, SelectPantryItem, SelectWorkoutSession, StorageError,
    Tx, time_text,
};
use crate::supplements;

/// How many of one kind are offered, so a full kitchen isn't a list to read.
const OF_A_KIND: usize = 3;
const TO_COOK: usize = 2;
/// With fewer things here than this, dishes that need a few things are offered too.
const FEW: usize = 3;
/// More to buy than this isn't quick.
const NEEDS: usize = 4;

pub fn routes(db: CoachDb) -> Router {
    Router::new().route("/", get(read)).with_state(db)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Leftovers,
    Ready,
    Shake,
    Cook,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OfferView {
    kind: Kind,
    /// Of the batch in the kitchen, the shake or the recipe.
    id: String,
    name: String,
    /// One serving, in words.
    portion: Option<String>,
    protein_g: Option<u32>,
    kcal: Option<u32>,
    /// Those numbers are worked out, not from a label or the owner.
    about: bool,
    why: String,
    image_url: Option<String>,
    /// What isn't in the kitchen, for a dish.
    needs: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Left {
    kcal: Option<u32>,
    protein_g: Option<u32>,
    /// Some of what was eaten is only estimated, so these are too.
    kcal_about: bool,
    protein_about: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EatNow {
    /// The day the owner got up on: where what they eat now counts.
    day: Date,
    late: bool,
    after_workout: bool,
    /// Of that day. Null when it isn't known, or there is nothing left of it.
    left: Left,
    offers: Vec<OfferView>,
}

/// One serving of a food that is ready, as far as its label or USDA says.
pub struct Serving {
    pub ready: &'static Ready,
    values: Option<Nutrients>,
    from_label: bool,
}

impl Serving {
    /// `None` for a food that isn't eaten as it is.
    pub fn of(name: &str, product: Option<&ProductData>, usda: &Usda) -> Option<Self> {
        let ready = ready(name)?;
        let label = product
            .filter(|product| product.per_100_unit.as_deref() == Some("g"))
            .and_then(|product| product.per_100.clone());
        let from_label = label.is_some();
        let values = match label {
            Some(label) => Some(label),
            None => (foods::all().iter())
                .find(|known| known.name == ready.food)
                .and_then(|known| usda.get(*known.usda.first()?))
                .map(|food| food.per_100g.clone()),
        };
        Some(Self {
            ready,
            values,
            from_label,
        })
    }

    fn value(&self, per_100g: impl Fn(&Nutrients) -> Option<f64>) -> Option<f64> {
        let per_100g = per_100g(self.values.as_ref()?)?;
        Some(per_100g * f64::from(self.ready.grams) / 100.0)
    }

    /// As the diary keeps it.
    pub fn entry(&self, name: &str, servings: f64) -> FoodEntry {
        let whole = |value: Option<f64>| value.map(|value| (value * servings).round() as u16);
        FoodEntry {
            name: name.to_owned(),
            portion: match servings {
                1.0 => self.ready.portion.to_owned(),
                servings => format!("{servings} x {}", self.ready.portion),
            },
            // Without a label it is a usual serving of the food in general.
            source: if self.from_label {
                FoodSource::PackageLabel
            } else {
                FoodSource::Estimate
            },
            calories: whole(self.value(|n| n.kcal)),
            protein_g: whole(self.value(|n| n.protein_g)),
            carbs_g: whole(self.value(|n| n.carbs_g)),
            fat_g: whole(self.value(|n| n.fat_g)),
            of_dish: None,
        }
    }
}

fn trained(tx: &Tx<'_>, s: Schema) -> DbResult<bool> {
    let since = time_text(clock::now() - SignedDuration::from_hours(AFTER_WORKOUT_HOURS));
    let rows: Vec<SelectWorkoutSession> = tx
        .select(())
        .from(s.workout_session)
        .r#where((
            is_not_null(s.workout_session.finished_at),
            gte(s.workout_session.finished_at, &since),
            is_null(s.workout_session.deleted_at),
            // One logged on a later day only knows its day.
            is_null(s.workout_session.logged_at),
        ))
        .all()?;
    Ok(!rows.is_empty())
}

struct Found {
    offer: Offer,
    view: OfferView,
}

fn found(offer: Offer, now: &Now, numbers_off: bool, view: OfferView) -> Found {
    let offer = Offer {
        protein_g: offer.protein_g.filter(|_| !numbers_off),
        kcal: offer.kcal.filter(|_| !numbers_off),
        ..offer
    };
    let whole = |value: Option<f64>| value.map(|value| value.round() as u32);
    Found {
        view: OfferView {
            protein_g: whole(offer.protein_g),
            kcal: whole(offer.kcal),
            about: offer.about,
            why: why(&offer, now),
            ..view
        },
        offer,
    }
}

fn blank(kind: Kind, id: &str, name: &str) -> OfferView {
    OfferView {
        kind,
        id: id.to_owned(),
        name: name.to_owned(),
        portion: None,
        protein_g: None,
        kcal: None,
        about: false,
        why: String::new(),
        image_url: None,
        needs: Vec::new(),
    }
}

/// Days until a food's date, when it isn't past it.
fn good_for(item: &SelectPantryItem, today: Date) -> Result<Option<i32>, ()> {
    let Some(date) = item
        .expires_on
        .as_deref()
        .and_then(|on| on.parse::<Date>().ok())
    else {
        return Ok(None);
    };
    let days = (date - today).get_days();
    if days < 0 { Err(()) } else { Ok(Some(days)) }
}

fn view(tx: &Tx<'_>, s: Schema) -> DbResult<EatNow> {
    let today = clock::today();
    let loaded = load(tx, s, today)?;
    let awake = Awake::load(tx, s, today, today)?;
    let up = loaded.up;
    let request = loaded.request();
    let amount = |left: &Nutrient| left.may_be_left().map(|(_, most)| most as f64);
    let now = Now {
        protein_left: amount(&loaded.protein),
        kcal_left: amount(&loaded.energy),
        after_workout: trained(tx, s)?,
        late: up < today,
    };
    let numbers_off = loaded.numbers_off;
    let avoids = |name: &str| loaded.avoids(name);

    let products = Products::load(tx, s)?;
    let items: Vec<SelectPantryItem> = tx
        .select(())
        .from(s.pantry_item)
        .r#where(is_null(s.pantry_item.deleted_at))
        .all()?;
    let mut all: Vec<Found> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for item in items.iter().filter(|item| item.quantity_milli != Some(0)) {
        if let Some(cook_id) = &item.cook_id {
            // Half a serving left is still something to eat, but not one serving.
            if item.quantity_milli.is_none_or(|milli| milli < 1000) {
                continue;
            }
            let cook: Option<SelectCook> = tx
                .select(())
                .from(s.cook)
                .r#where(eq(s.cook.id, cook_id))
                .get()?;
            let Some(cook) = cook else { continue };
            let frozen = item.location == "freezer";
            let old = (cook.day.as_deref().and_then(|day| day.parse::<Date>().ok()))
                .map_or(0, |day| (today - day).get_days());
            let left = LEFTOVER_DAYS - old;
            if !frozen && left < 0 {
                continue;
            }
            let serving = cook.serving.as_ref();
            let known = |value: Option<u16>| value.map(f64::from);
            let offer = Offer {
                way: Way::Leftovers,
                minutes: Some(5),
                protein_g: known(serving.and_then(|one| one.protein_g)),
                kcal: known(serving.and_then(|one| one.calories)),
                about: serving.is_some_and(FoodEntry::is_estimate),
                good_for: (!frozen).then_some(left),
                had: false,
            };
            let recipe = loaded.rows.get(&cook.recipe_id).map(|(row, _)| row);
            let view = OfferView {
                portion: Some(
                    if frozen {
                        "1 serving, frozen"
                    } else {
                        "1 serving"
                    }
                    .to_owned(),
                ),
                image_url: (recipe.filter(|row| row.image_path.is_some()))
                    .map(|row| image_url(&row.id)),
                ..blank(Kind::Leftovers, &item.id, &item.name)
            };
            all.push(found(offer, &now, numbers_off, view));
            continue;
        }
        let Ok(good_for) = good_for(item, today) else {
            continue;
        };
        let product = products.of(item).map(|row| &row.payload);
        let Some(serving) = Serving::of(&item.name, product, &loaded.usda) else {
            continue;
        };
        // Another batch of the same food is no other choice.
        if seen.contains(&serving.ready.food) || avoids(&item.name) {
            continue;
        }
        seen.push(serving.ready.food);
        let offer = Offer {
            way: Way::Ready,
            minutes: Some(serving.ready.minutes),
            protein_g: serving.value(|n| n.protein_g),
            kcal: serving.value(|n| n.kcal),
            about: !serving.from_label,
            good_for,
            had: false,
        };
        let view = OfferView {
            portion: Some(serving.ready.portion.to_owned()),
            ..blank(Kind::Ready, &item.id, &item.name)
        };
        all.push(found(offer, &now, numbers_off, view));
    }
    for shake in supplements::shakes(tx, s)? {
        let offer = Offer {
            way: Way::Shake,
            minutes: Some(0),
            protein_g: shake.values.protein_g,
            kcal: shake.values.calories,
            about: false,
            good_for: None,
            had: shake.had,
        };
        let view = OfferView {
            portion: shake.amount,
            ..blank(Kind::Shake, &shake.id, &shake.name)
        };
        all.push(found(offer, &now, numbers_off, view));
    }

    let here = all.len();
    let pantry = Pantry::new(loaded.stocks.iter().cloned());
    let meal = Meal::at_hour(awake.meal_hour());
    let quick = |cook_now: bool| Request {
        meal: Some(meal),
        cook_now,
        max_minutes: Some(QUICK_MINUTES),
        shops_first: !cook_now,
        ..request.clone()
    };
    let mut dishes = suggest(&loaded.candidates, &pantry, &[], &quick(true));
    dishes.truncate(TO_COOK);
    if here + dishes.len() < FEW {
        let known: Vec<String> = dishes.iter().map(|d| d.candidate.dish_id.clone()).collect();
        dishes.extend(
            suggest(&loaded.candidates, &pantry, &[], &quick(false))
                .into_iter()
                .filter(|dish| !known.contains(&dish.candidate.dish_id))
                .filter(|dish| dish.breakdown.missing.len() <= NEEDS)
                .take(TO_COOK),
        );
    }
    for dish in dishes {
        let candidate = dish.candidate;
        let per = candidate.per_serving;
        let offer = Offer {
            way: Way::Cook,
            minutes: candidate.total_minutes.or(candidate.steps_minutes),
            protein_g: per.and_then(|per| per.protein_g),
            kcal: per.and_then(|per| per.kcal),
            about: per.is_some_and(|per| per.basis == NutritionBasis::Estimated),
            good_for: None,
            had: false,
        };
        let row = loaded.rows.get(&candidate.recipe_id).map(|(row, _)| row);
        let mut needs: Vec<String> = (dish.breakdown.missing.iter())
            .map(|line| foods::on_a_list(&line.name, None).0)
            .collect();
        needs.dedup();
        let view = OfferView {
            needs,
            image_url: (row.filter(|row| row.image_path.is_some())).map(|row| image_url(&row.id)),
            ..blank(Kind::Cook, &candidate.recipe_id, &candidate.name)
        };
        // How much of it anyone eats isn't known: said of all of it, and counted for nothing.
        let dish = candidate.whole.filter(|_| candidate.feeds().is_none());
        let mut one = found(offer, &now, numbers_off, view);
        if let Some(dish) = dish.filter(|d| d.kcal.is_some() || d.protein_g.is_some()) {
            let whole = |value: Option<f64>| value.map(|value| value.round() as u32);
            one.view = OfferView {
                portion: Some("The whole dish".to_owned()),
                kcal: whole(dish.kcal),
                protein_g: whole(dish.protein_g),
                about: true,
                ..one.view
            };
        }
        all.push(one);
    }
    // What must be bought first is never "right now".
    all.sort_by_key(|one| (!one.view.needs.is_empty(), order(&one.offer, &now)));
    let mut of_a_kind = [0; 4];
    all.retain(|one| {
        let count = &mut of_a_kind[one.offer.way as usize];
        *count += 1;
        *count <= OF_A_KIND
    });

    let whole = |left: Option<u64>| {
        left.filter(|left| *left > 0 && !numbers_off)
            .and_then(|left| u32::try_from(left).ok())
    };
    Ok(EatNow {
        day: up,
        late: now.late,
        after_workout: now.after_workout,
        left: Left {
            kcal: whole(request.remaining.kcal),
            protein_g: whole(request.remaining.protein_g),
            kcal_about: loaded.energy.estimated > 0,
            protein_about: loaded.protein.estimated > 0,
        },
        offers: all.into_iter().map(|one| one.view).collect(),
    })
}

fn unavailable(error: StorageError) -> (StatusCode, &'static str) {
    eprintln!("What to eat now is unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't open what's here to eat. Try again.",
    )
}

async fn read(State(db): State<CoachDb>) -> Result<Json<EatNow>, (StatusCode, &'static str)> {
    db.read(view).await.map(Json).map_err(unavailable)
}

#[cfg(test)]
mod tests;
