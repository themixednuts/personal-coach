//! How well protein and energy are known for every recipe of a library: `COACH_WEEKS_DATABASE`.
use coach_core::amounts;
use serde_json::json;

use super::*;

#[tokio::test]
#[ignore = "needs a copy of a database with recipes"]
async fn write_amounts() {
    let path = std::path::PathBuf::from(std::env::var("COACH_WEEKS_DATABASE").unwrap());
    let db = CoachDb::open(&path).unwrap();
    let out = db
        .read(|tx, s| {
            let usda = crate::recipes::nutrition::usda(tx, s)?;
            let loaded = load(tx, s, jiff::civil::date(2027, 1, 4))?;
            let all = loaded.candidates.iter().map(|c| {
                let (row, _) = &loaded.rows[&c.recipe_id];
                let stated = row.declared_nutrition.as_ref().map(|stated| &stated.per_serving);
                let all = amounts::in_all(&c.lines, &usda, |_| None);
                json!({
                    "name": c.name, "course": c.course, "grams": [all.grams.middle(), all.grams.off()],
                    "kcal": [all.kcal.middle(), all.kcal.off()],
                    "protein": [all.protein_g.middle(), all.protein_g.off()],
                    "known": all.known(), "told": [all.energy(), all.protein()],
                    "open": [all.open_kcal.is_finite().then_some(all.open_kcal), all.open_protein_g.is_finite().then_some(all.open_protein_g)],
                    "servings": row.servings, "yield": row.yield_text,
                    "stated": stated.map(|per| [per.kcal, per.protein_g]), "between": all.kcal_between(),
                    "unbounded": all.unbounded.iter().map(|u| json!([u.line, u.reason])).collect::<Vec<_>>(),
                    "lines": c.lines.iter().map(|l| {
                        let one = amounts::in_all(std::slice::from_ref(l), &usda, |_| None);
                        json!([l.line, l.unit, one.grams.middle(), one.grams.off(), one.protein_g.middle(), one.protein_g.off(), one.kcal.middle(), one.kcal.off()])
                    }).collect::<Vec<_>>(),
                })
            });
            Ok(all.collect::<Vec<_>>())
        })
        .await
        .unwrap();
    let to = std::env::var("COACH_AMOUNTS_OUT").unwrap();
    std::fs::write(to, serde_json::to_string(&out).unwrap()).unwrap();
}
