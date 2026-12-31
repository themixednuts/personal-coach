//! What to eat right now: what is ready in the kitchen, a saved shake, or something quick to make,
//! in the order that fits the moment, and why in a few words. It never says not to eat, at any
//! hour or after any amount.

use crate::{foods, nutrition::ESTIMATE_OFF, suggest::compact_key};

/// Longer than this and it isn't "right now".
pub const QUICK_MINUTES: u32 = 20;
/// For this long after a workout, protein comes first and nobody wants to cook.
pub const AFTER_WORKOUT_HOURS: i64 = 3;
/// Something with this much protein is a good part of a meal's.
const GOOD_PROTEIN: f64 = 20.0;
const SOME_PROTEIN: f64 = 10.0;
/// Less than this left of the day's protein is as good as there.
const PROTEIN_THERE: f64 = 10.0;

/// A food eaten as it is, and one serving of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    /// Its name in the table of foods.
    pub food: &'static str,
    pub grams: u16,
    /// The serving, in words.
    pub portion: &'static str,
    pub minutes: u32,
}

const fn ready_now(food: &'static str, grams: u16, portion: &'static str) -> Ready {
    Ready {
        food,
        grams,
        portion,
        minutes: 0,
    }
}

/// Servings as on US labels: what the FDA says is customarily eaten at once (21 CFR 101.12), to
/// the nearest whole piece.
const READY: &[Ready] = &[
    ready_now("greek yogurt", 170, "6 oz"),
    ready_now("yogurt", 170, "6 oz"),
    ready_now("cottage cheese", 110, "1/2 cup"),
    Ready {
        minutes: 10,
        ..ready_now("egg", 100, "2 eggs")
    },
    ready_now("tuna", 85, "3 oz"),
    ready_now("sardine", 85, "3 oz"),
    ready_now("smoked salmon", 55, "2 oz"),
    ready_now("ham", 55, "2 oz"),
    ready_now("milk", 244, "1 cup"),
    ready_now("cheddar cheese", 30, "1 oz"),
    ready_now("mozzarella", 30, "1 oz"),
    ready_now("mozzarella ball", 30, "1 oz"),
    ready_now("feta cheese", 30, "1 oz"),
    ready_now("parmesan", 30, "1 oz"),
    ready_now("almond", 30, "1 oz"),
    ready_now("peanut", 30, "1 oz"),
    ready_now("cashew", 30, "1 oz"),
    ready_now("walnut", 30, "1 oz"),
    ready_now("pistachio", 30, "1 oz"),
    ready_now("pecan", 30, "1 oz"),
    ready_now("hazelnut", 30, "1 oz"),
    ready_now("peanut butter", 32, "2 tbsp"),
    ready_now("hummus", 30, "2 tbsp"),
    ready_now("bread", 50, "2 slices"),
    ready_now("banana", 118, "1"),
    ready_now("apple", 182, "1"),
    ready_now("orange", 140, "1"),
    ready_now("pear", 178, "1"),
    ready_now("peach", 150, "1"),
    ready_now("strawberry", 140, "1 cup"),
    ready_now("raspberry", 140, "1 cup"),
    ready_now("blueberry", 140, "1 cup"),
    ready_now("mango", 140, "1 cup"),
    ready_now("pineapple", 140, "1 cup"),
];

/// One serving of a food by its name, when it is eaten as it is. Raw fish isn't.
pub fn ready(name: &str) -> Option<&'static Ready> {
    let (known, _) = foods::find(&compact_key(&crate::suggest::match_key(name, None)?))?;
    let said = name.to_lowercase();
    let raw = |ready: &Ready| {
        ready.food == "tuna"
            && !["can", "tin", "pouch"]
                .iter()
                .any(|word| said.contains(word))
    };
    let cooking = ["ground", "cooking", "baking"]
        .iter()
        .any(|word| said.contains(word));
    (READY.iter())
        .find(|ready| ready.food == known.name)
        .filter(|ready| !raw(ready) && !cooking)
}

/// The moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    /// The most that may be left of the day since getting up: more than what is counted when some of
    /// that is an estimate. `None` without a target, or with something in the diary nobody knows the
    /// numbers of.
    pub protein_left: Option<f64>,
    pub kcal_left: Option<f64>,
    pub after_workout: bool,
    /// After midnight, before sleep.
    pub late: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Way {
    /// Cooked before.
    Leftovers,
    Ready,
    Shake,
    /// To make from what is here.
    Cook,
}

/// Something to eat, as far as it is known.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    pub way: Way,
    /// Until it can be eaten. `None` when nobody says.
    pub minutes: Option<u32>,
    pub protein_g: Option<f64>,
    pub kcal: Option<f64>,
    /// Those are worked out or guessed, so the least they may be is what counts.
    pub about: bool,
    /// Days until it is no longer good, when that is near.
    pub good_for: Option<i32>,
    /// A shake they had since they got up.
    pub had: bool,
}

/// What puts one before another; the smaller comes first. What isn't known neither helps nor
/// hurts.
pub fn order(offer: &Offer, now: &Now) -> impl Ord + use<> {
    let wants_protein = now.after_workout || now.protein_left.is_some_and(|g| g >= PROTEIN_THERE);
    let least = if offer.about { 1.0 - ESTIMATE_OFF } else { 1.0 };
    let protein = match offer.protein_g.map(|grams| grams * least) {
        _ if !wants_protein => 0,
        Some(grams) if grams >= GOOD_PROTEIN => 0,
        Some(_) if offer.protein_g.is_some_and(|grams| grams < SOME_PROTEIN) => 2,
        _ => 1,
    };
    let more_than_left = (now.kcal_left.zip(offer.kcal))
        .is_some_and(|(left, kcal)| left > 0.0 && kcal * least > left * 1.1);
    (
        offer.had,
        offer.way == Way::Cook && (now.late || now.after_workout),
        offer.good_for.is_none_or(|days| days > 1),
        protein,
        more_than_left,
        offer.way,
        offer.minutes.unwrap_or(u32::MAX),
    )
}

/// Why it is there, in a few words.
pub fn why(offer: &Offer, now: &Now) -> String {
    let mut parts = Vec::new();
    match offer.good_for {
        Some(0) => parts.push("best eaten today".to_owned()),
        Some(1) => parts.push("best eaten by tomorrow".to_owned()),
        _ => {}
    }
    if let Some(grams) = offer.protein_g.filter(|grams| *grams >= SOME_PROTEIN) {
        let about = if offer.about { "about " } else { "" };
        let after = if now.after_workout && grams >= GOOD_PROTEIN {
            " after your workout"
        } else {
            ""
        };
        parts.push(format!("{about}{} g protein{after}", grams.round()));
    }
    match (offer.way, offer.minutes) {
        (Way::Cook, _) | (_, None) => {}
        (Way::Leftovers, Some(_)) => parts.push("only to warm up".to_owned()),
        (_, Some(0)) => parts.push("nothing to cook".to_owned()),
        (_, Some(minutes)) => parts.push(format!("{minutes} min")),
    }
    if offer.had {
        parts.push("you had one today".to_owned());
    }
    let mut why = parts.join(", ");
    if let Some(first) = why.get(..1) {
        let first = first.to_uppercase();
        why.replace_range(..1, &first);
    }
    why
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer(way: Way, protein_g: Option<f64>) -> Offer {
        Offer {
            way,
            minutes: Some(if way == Way::Cook { 15 } else { 0 }),
            protein_g,
            kcal: None,
            about: false,
            good_for: None,
            had: false,
        }
    }

    fn first(offers: &[Offer], now: Now) -> Offer {
        *(offers.iter())
            .min_by_key(|offer| order(offer, &now))
            .unwrap()
    }

    #[test]
    fn every_ready_food_is_in_the_table() {
        for one in READY {
            assert!(
                foods::all().iter().any(|known| known.name == one.food),
                "{}",
                one.food
            );
        }
        assert_eq!(ready("Greek yogurt").unwrap().grams, 170);
        assert_eq!(ready("Eggs").unwrap().minutes, 10);
        assert_eq!(ready("Canned tuna").unwrap().food, "tuna");
        for not in [
            "Tuna steak",
            "Ground almonds",
            "Cooking apples",
            "Chicken breast",
        ] {
            assert_eq!(ready(not), None, "{not}");
        }
    }

    #[test]
    fn what_goes_off_comes_first_and_then_protein() {
        let now = Now {
            protein_left: Some(60.0),
            ..Now::default()
        };
        let fruit = offer(Way::Ready, Some(1.0));
        let shake = offer(Way::Shake, Some(24.0));
        let unknown = offer(Way::Leftovers, None);
        assert_eq!(first(&[fruit, unknown, shake], now), shake);
        assert_eq!(first(&[fruit, unknown], now), unknown);
        let old = Offer {
            good_for: Some(1),
            ..unknown
        };
        assert_eq!(first(&[fruit, shake, old], now), old);
        // With the day's protein there, what is cooked comes before a shake.
        let there = Now {
            protein_left: Some(0.0),
            ..now
        };
        assert_eq!(first(&[shake, unknown], there), unknown);
    }

    #[test]
    fn an_estimate_counts_only_for_what_it_surely_is() {
        let now = Now {
            protein_left: Some(60.0),
            kcal_left: Some(500.0),
            ..Now::default()
        };
        let label = offer(Way::Shake, Some(24.0));
        let guess = Offer {
            about: true,
            ..offer(Way::Leftovers, Some(24.0))
        };
        assert_eq!(first(&[guess, label], now), label, "it may be 16 g");
        let surely = Offer {
            protein_g: Some(38.0),
            ..guess
        };
        assert_eq!(first(&[surely, label], now), surely);
        // Nor is it held against it that it may be more than what is left.
        let (big, small) = (
            Offer {
                kcal: Some(700.0),
                ..surely
            },
            surely,
        );
        assert!(order(&big, &now).cmp(&order(&small, &now)).is_eq());
        let measured = Offer {
            about: false,
            ..big
        };
        assert!(order(&measured, &now) > order(&small, &now));
    }

    #[test]
    fn nobody_cooks_at_night_or_after_a_workout() {
        let cook = offer(Way::Cook, Some(40.0));
        let fruit = offer(Way::Ready, Some(1.0));
        let want = Now {
            protein_left: Some(60.0),
            ..Now::default()
        };
        assert_eq!(first(&[fruit, cook], want), cook);
        for now in [
            Now { late: true, ..want },
            Now {
                after_workout: true,
                ..want
            },
        ] {
            assert_eq!(first(&[fruit, cook], now), fruit);
        }
    }

    #[test]
    fn it_says_why_and_never_not_to() {
        let now = Now {
            after_workout: true,
            kcal_left: Some(-300.0),
            ..Now::default()
        };
        let shake = offer(Way::Shake, Some(24.0));
        assert_eq!(
            why(&shake, &now),
            "24 g protein after your workout, nothing to cook"
        );
        let left = Offer {
            good_for: Some(0),
            about: true,
            ..offer(Way::Leftovers, Some(38.4))
        };
        assert_eq!(
            why(&left, &Now::default()),
            "Best eaten today, about 38 g protein, only to warm up"
        );
        assert_eq!(why(&offer(Way::Cook, None), &now), "");
        // Over the day's energy, nothing moves.
        let big = Offer {
            kcal: Some(900.0),
            ..shake
        };
        assert!(order(&big, &now).cmp(&order(&shake, &now)).is_eq());
    }
}
