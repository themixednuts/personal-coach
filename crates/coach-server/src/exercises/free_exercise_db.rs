//! free-exercise-db (public domain), pinned to one upstream commit. See
//! `catalog/exercises-free-exercise-db.ATTRIBUTION.md` for provenance.

use std::collections::BTreeSet;

use coach_core::exercises::MuscleArea;
use coach_core::exercises::{
    Category, Exercise, ExerciseEquipment, ExerciseMedia, ExerciseSource, Force, ImageMedia, Level,
    Mechanic, fold,
};
use serde::Deserialize;

pub const UPSTREAM_COMMIT: &str = "f00c92c7dcf1216a928a52c3706c7ce8e2f71ed5";
pub const DATA: &str = include_str!("../../catalog/exercises-free-exercise-db.json");
const LICENSE: &str = "Unlicense (public domain)";
const LICENSE_URL: &str = "https://unlicense.org";
const CREDIT: &str = "free-exercise-db by yuhonas";

/// Source muscles with no body-map area. The body map draws the neck as silhouette only.
pub const UNMAPPED_MUSCLES: [&str; 1] = ["neck"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Raw {
    id: String,
    name: String,
    force: Option<Force>,
    level: Level,
    mechanic: Option<Mechanic>,
    equipment: Option<String>,
    primary_muscles: Vec<String>,
    secondary_muscles: Vec<String>,
    instructions: Vec<String>,
    category: String,
    images: Vec<String>,
}

pub struct Imported {
    pub exercise: Exercise,
    /// Upstream image paths such as `Barbell_Squat/0.jpg`, in media order.
    pub images: Vec<String>,
}

pub fn image_source_url(path: &str) -> String {
    format!(
        "https://raw.githubusercontent.com/yuhonas/free-exercise-db/{UPSTREAM_COMMIT}/exercises/{path}"
    )
}

/// `<id>/<n>.jpg` with an id of ASCII letters, digits, `_` and `-`, so it is safe as a
/// relative path under the cache directory.
pub fn valid_image_path(path: &str) -> bool {
    let Some((folder, file)) = path.split_once('/') else {
        return false;
    };
    let Some(number) = file.strip_suffix(".jpg") else {
        return false;
    };
    !folder.is_empty()
        && folder
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        && !number.is_empty()
        && number.bytes().all(|byte| byte.is_ascii_digit())
}

pub fn import(data: &str) -> Result<Vec<Imported>, String> {
    let rows: Vec<Raw> = serde_json::from_str(data).map_err(|error| error.to_string())?;
    rows.into_iter()
        .map(|row| normalize(row).map_err(|error| format!("free-exercise-db: {error}")))
        .collect()
}

fn normalize(row: Raw) -> Result<Imported, String> {
    let id = fold(&row.id).replace(' ', "-");
    let mut primary_areas = Vec::new();
    let mut secondary_areas = Vec::new();
    let mut unmapped_muscles = Vec::new();
    for (muscles, areas) in [
        (&row.primary_muscles, &mut primary_areas),
        (&row.secondary_muscles, &mut secondary_areas),
    ] {
        for muscle in muscles {
            match muscle_areas(muscle, &row.name).map_err(|error| format!("{}: {error}", row.id))? {
                Some(mapped) => {
                    for area in mapped {
                        if !areas.contains(&area) {
                            areas.push(area);
                        }
                    }
                }
                None if !unmapped_muscles.contains(muscle) => unmapped_muscles.push(muscle.clone()),
                None => {}
            }
        }
    }
    secondary_areas.retain(|area| !primary_areas.contains(area));
    for path in &row.images {
        if !valid_image_path(path) {
            return Err(format!("{}: unexpected image path {path}", row.id));
        }
    }
    let media = row
        .images
        .iter()
        .enumerate()
        .map(|(index, path)| {
            ExerciseMedia::Image(ImageMedia {
                url: super::image_url(&id, index),
                source_url: image_source_url(path),
                credit: CREDIT.to_owned(),
                license: LICENSE.to_owned(),
                license_url: LICENSE_URL.to_owned(),
                shows: None,
            })
        })
        .collect();
    let exercise = Exercise {
        category: category(&row.category).map_err(|error| format!("{}: {error}", row.id))?,
        equipment: equipment(row.equipment.as_deref(), &row.name)
            .map_err(|error| format!("{}: {error}", row.id))?,
        id,
        aliases: Vec::new(),
        force: row.force,
        level: row.level,
        mechanic: row.mechanic,
        primary_muscles: row.primary_muscles,
        secondary_muscles: row.secondary_muscles,
        primary_areas,
        secondary_areas,
        unmapped_muscles,
        instructions: row
            .instructions
            .iter()
            .map(|step| step.trim().to_owned())
            .filter(|step| !step.is_empty())
            .collect(),
        media,
        source: ExerciseSource {
            name: "free-exercise-db".to_owned(),
            url: format!(
                "https://github.com/yuhonas/free-exercise-db/blob/{UPSTREAM_COMMIT}/exercises/{}.json",
                row.id
            ),
            source_id: row.id,
            license: LICENSE.to_owned(),
            license_url: LICENSE_URL.to_owned(),
            attribution: CREDIT.to_owned(),
        },
        name: row.name,
    };
    Ok(Imported {
        exercise,
        images: row.images,
    })
}

/// True when `name` has a word starting with any of `prefixes` (each may span words).
fn has_word(name: &str, prefixes: &[&str]) -> bool {
    let padded = format!(" {}", fold(name));
    prefixes
        .iter()
        .any(|prefix| padded.contains(&format!(" {prefix}")))
}

/// Mapping table from the design research (§1.6). `None` means explicitly unmapped.
pub fn muscle_areas(muscle: &str, name: &str) -> Result<Option<Vec<MuscleArea>>, String> {
    use MuscleArea::*;
    Ok(Some(match muscle {
        "abdominals" if twisting(name) => vec![Abs, Obliques],
        "abdominals" => vec![Abs],
        "abductors" => vec![Abductors],
        "adductors" => vec![Adductor],
        "biceps" => vec![Biceps],
        "calves" => vec![Calves],
        "chest" => vec![Chest],
        "forearms" => vec![Forearm],
        "glutes" => vec![Gluteal],
        "hamstrings" => vec![Hamstring],
        "lats" | "middle back" => vec![UpperBack],
        "lower back" => vec![LowerBack],
        "quadriceps" => vec![Quadriceps],
        "shoulders" if rear_shoulders(name) => vec![BackDeltoids],
        "shoulders" => vec![FrontDeltoids],
        "traps" => vec![Trapezius],
        "triceps" => vec![Triceps],
        unmapped if UNMAPPED_MUSCLES.contains(&unmapped) => return Ok(None),
        unknown => return Err(format!("unknown muscle {unknown:?}")),
    }))
}

/// Pulling the arm back or rotating it out works the rear deltoid; presses and raises the front.
fn rear_shoulders(name: &str) -> bool {
    !has_word(name, &["upright"])
        && (has_word(
            name,
            &[
                "rear",
                "face pull",
                "row",
                "pull apart",
                "back fly",
                "external rotation",
                "pull up",
                "pullup",
                "chin up",
                "pulldown",
                "pull down",
            ],
        ) || (has_word(name, &["reverse"]) && has_word(name, &["fly"])))
}

fn twisting(name: &str) -> bool {
    has_word(
        name,
        &[
            "twist",
            "russian",
            "oblique",
            "side bend",
            "woodchop",
            "wood chop",
            "side plank",
            "windmill",
            "bicycle",
            "rotation",
            "side jackknife",
            "side crunch",
            "cross body crunch",
            "saxon",
        ],
    )
}

fn category(value: &str) -> Result<Category, String> {
    Ok(match value {
        "strength" => Category::Strength,
        "stretching" => Category::Stretching,
        "cardio" => Category::Cardio,
        "plyometrics" => Category::Plyometrics,
        "powerlifting" => Category::Powerlifting,
        "olympic weightlifting" => Category::OlympicWeightlifting,
        "strongman" => Category::Strongman,
        unknown => return Err(format!("unknown category {unknown:?}")),
    })
}

/// Upstream lists one item; benches, pull-up bars and squat racks are inferred from the name.
pub fn equipment(value: Option<&str>, name: &str) -> Result<BTreeSet<ExerciseEquipment>, String> {
    use ExerciseEquipment::*;
    // Null rows are nearly all stretches and drills.
    let base = match value {
        None | Some("body only") => BodyOnly,
        Some("barbell") => Barbell,
        Some("dumbbell") => Dumbbells,
        Some("kettlebells") => Kettlebell,
        Some("cable") => CableStation,
        Some("machine") => Machine,
        Some("bands") => Bands,
        Some("e-z curl bar") => EzBar,
        Some("medicine ball") => MedicineBall,
        Some("exercise ball") => ExerciseBall,
        Some("foam roll") => FoamRoll,
        Some("other") if has_word(name, &["band assisted"]) => Bands,
        Some("other") => Other,
        Some(unknown) => return Err(format!("unknown equipment {unknown:?}")),
    };
    let mut items = BTreeSet::from([base]);
    let free_weight = matches!(base, Barbell | Dumbbells | EzBar);
    if (has_word(name, &["bench"]) && !has_word(name, &["no hyperextension bench"]))
        || (free_weight && has_word(name, &["incline", "decline"]))
    {
        items.insert(Bench);
    }
    if matches!(base, BodyOnly | Bands | Other)
        && has_word(
            name,
            &[
                "pull up",
                "pullup",
                "chin up",
                "chinup",
                "hanging",
                "muscle up",
            ],
        )
    {
        items.insert(PullUpBar);
    }
    if base == Barbell && has_word(name, &["squat", "rack"]) {
        items.insert(SquatRack);
    }
    if base == BodyOnly {
        // These source instructions explicitly set a bar in a rack. Neither a bare
        // floor nor a doorway pull-up bar provides the required height and support.
        if has_word(name, &["inverted row", "body tricep press"]) {
            items.extend([Barbell, SquatRack]);
        }
        if has_word(name, &["push up", "pushup"]) && has_word(name, &["incline", "decline"]) {
            items.insert(Bench);
        }
        if has_word(name, &["dumbbell"]) {
            items.insert(Dumbbells);
        }
        if has_word(name, &["exercise ball"]) {
            items.insert(ExerciseBall);
        }
        if has_word(name, &["dips"]) && !has_word(name, &["bench"]) {
            items.insert(Other);
        }
    }
    if items.len() > 1 {
        items.remove(&BodyOnly);
    }
    Ok(items)
}
