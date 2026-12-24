//! Exercise library under `/v1/fitness/exercises`: free-exercise-db plus our own 3D clips
//! (`catalog/exercise-clips.json`). Static content, loaded once at startup.

use std::{
    collections::{BTreeSet, HashMap},
    error::Error,
    sync::Arc,
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use coach_core::exercises::{
    Category, Exercise, ExerciseEquipment, ExerciseMedia, ExerciseQuery, ExerciseSource, Level,
    MediaKind, MoveEnd, MuscleArea, TechniqueVideo, search,
};
use coach_core::lesson::{self, MoveLesson};
use serde::{Deserialize, Serialize};

mod free_exercise_db;
mod images;

pub use images::{ImageCache, ImageFetcher, Upstream};

type Reply = (StatusCode, &'static str);

const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: usize = 200;
const NOT_FOUND: Reply = (StatusCode::NOT_FOUND, "Unknown exercise.");

pub fn image_url(id: &str, index: usize) -> String {
    format!("/v1/fitness/exercises/{id}/image/{index}")
}

/// Our 3D clips: most belong to a library exercise, keyed by its id; a clip with no library
/// match ships as an exercise of our own.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Clips {
    linked: Vec<LinkedClip>,
    own: Vec<OwnExercise>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LinkedClip {
    exercise_id: String,
    /// The clip's own name for the exercise, searchable as an alias.
    alias: Option<String>,
    video: TechniqueVideo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OwnExercise {
    id: String,
    name: String,
    category: Category,
    level: Level,
    equipment: BTreeSet<ExerciseEquipment>,
    primary_muscles: Vec<String>,
    secondary_muscles: Vec<String>,
    primary_areas: Vec<MuscleArea>,
    secondary_areas: Vec<MuscleArea>,
    instructions: Vec<String>,
    video: TechniqueVideo,
}

impl OwnExercise {
    fn into_exercise(self) -> Exercise {
        let attribution = format!(
            "Written for Personal Coach. Clip: {} ({}).",
            self.video.credit, self.video.license
        );
        Exercise {
            source: ExerciseSource {
                name: "Personal Coach".to_owned(),
                source_id: self.id.clone(),
                url: String::new(),
                license: "Own writing".to_owned(),
                license_url: String::new(),
                attribution,
            },
            id: self.id,
            name: self.name,
            aliases: Vec::new(),
            category: self.category,
            force: None,
            level: self.level,
            mechanic: None,
            equipment: self.equipment,
            primary_muscles: self.primary_muscles,
            secondary_muscles: self.secondary_muscles,
            primary_areas: self.primary_areas,
            secondary_areas: self.secondary_areas,
            unmapped_muscles: Vec::new(),
            instructions: self.instructions,
            media: vec![ExerciseMedia::Video3d(self.video)],
        }
    }
}

/// Common names the library's own names miss (`catalog/exercise-aliases.json`), searchable
/// like the clips' aliases. Each entry says why.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Aliases {
    aliases: Vec<AliasEntry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AliasEntry {
    exercise_id: String,
    aliases: Vec<String>,
    why: String,
}

/// Which of an exercise's two photos shows the starting position its instructions describe
/// (`catalog/exercise-photo-order.json`). The library mixes the order up, so only pairs somebody
/// compared with the instructions are listed; `unclear` ones were looked at and stay unlabelled.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PhotoOrder {
    first_shows_start: Vec<String>,
    second_shows_start: Vec<String>,
    unclear: Vec<String>,
}

impl PhotoOrder {
    /// Labels the photos and puts the start first.
    fn apply(self, exercises: &mut [Exercise]) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for (ids, start) in [
            (self.first_shows_start, Some(0)),
            (self.second_shows_start, Some(1)),
            (self.unclear, None),
        ] {
            for id in ids {
                let exercise = exercises
                    .iter_mut()
                    .find(|exercise| exercise.id == id)
                    .ok_or_else(|| format!("photo order for unknown exercise {id}"))?;
                let mut photos: Vec<_> = exercise
                    .media
                    .iter_mut()
                    .filter_map(|media| match media {
                        ExerciseMedia::Image(photo) => Some(photo),
                        ExerciseMedia::Video3d(_) => None,
                    })
                    .collect();
                if photos.len() != 2 || !seen.insert(id.clone()) {
                    return Err(format!(
                        "photo order for {id} needs two photos and one entry"
                    ));
                }
                if let Some(start) = start {
                    photos[start].shows = Some(MoveEnd::Start);
                    photos[1 - start].shows = Some(MoveEnd::Finish);
                    let from = exercise.media.len() - 2;
                    exercise.media[from..].rotate_left(start);
                }
            }
        }
        Ok(())
    }
}

pub struct Library {
    exercises: Vec<Exercise>,
    /// Upstream image paths per exercise id, in the same order as its image media.
    images: HashMap<String, Vec<String>>,
    index: HashMap<String, usize>,
}

impl Library {
    pub fn load() -> Result<Self, Box<dyn Error + Send + Sync>> {
        let imported = free_exercise_db::import(free_exercise_db::DATA)?;
        let clips = serde_json::from_str(include_str!("../catalog/exercise-clips.json"))?;
        let aliases = serde_json::from_str(include_str!("../catalog/exercise-aliases.json"))?;
        let photos = serde_json::from_str(include_str!("../catalog/exercise-photo-order.json"))?;
        Ok(Self::build(imported, clips, aliases, photos)?)
    }

    fn build(
        imported: Vec<free_exercise_db::Imported>,
        clips: Clips,
        aliases: Aliases,
        photos: PhotoOrder,
    ) -> Result<Self, String> {
        let mut images = HashMap::new();
        let mut exercises = Vec::new();
        for entry in imported {
            images.insert(entry.exercise.id.clone(), entry.images);
            exercises.push(entry.exercise);
        }
        photos.apply(&mut exercises)?;
        for clip in clips.linked {
            let exercise = exercises
                .iter_mut()
                .find(|exercise| exercise.id == clip.exercise_id)
                .ok_or_else(|| format!("clip for unknown exercise {}", clip.exercise_id))?;
            if exercise.media_kind() == MediaKind::Video3d {
                return Err(format!("two clips for {}", clip.exercise_id));
            }
            // Our 3D clip stays the preferred media; source photos follow it.
            exercise.media.insert(0, ExerciseMedia::Video3d(clip.video));
            exercise.aliases.extend(clip.alias);
        }
        for entry in aliases.aliases {
            let exercise = exercises
                .iter_mut()
                .find(|exercise| exercise.id == entry.exercise_id)
                .ok_or_else(|| format!("alias for unknown exercise {}", entry.exercise_id))?;
            if entry.aliases.is_empty() || entry.why.trim().is_empty() {
                return Err(format!(
                    "alias entry for {} needs aliases and a why",
                    entry.exercise_id
                ));
            }
            exercise.aliases.extend(entry.aliases);
        }
        exercises.extend(clips.own.into_iter().map(OwnExercise::into_exercise));
        let mut index = HashMap::new();
        for (position, exercise) in exercises.iter().enumerate() {
            if index.insert(exercise.id.clone(), position).is_some() {
                return Err(format!("duplicate exercise id {}", exercise.id));
            }
            if let Some(ExerciseMedia::Video3d(video)) = exercise.media.first()
                && (video
                    .cues
                    .windows(2)
                    .any(|pair| pair[0].at_ms >= pair[1].at_ms)
                    || video
                        .cues
                        .iter()
                        .any(|cue| cue.label.trim().is_empty() || cue.cue.trim().is_empty()))
            {
                return Err(format!("invalid clip cues for {}", exercise.id));
            }
        }
        Ok(Self {
            exercises,
            images,
            index,
        })
    }

    pub fn exercises(&self) -> &[Exercise] {
        &self.exercises
    }

    fn find(&self, id: &str) -> Option<&Exercise> {
        self.index
            .get(id)
            .map(|&position| &self.exercises[position])
    }

    fn image_path(&self, id: &str, index: usize) -> Option<&str> {
        self.images.get(id)?.get(index).map(String::as_str)
    }
}

struct Exercises<F> {
    library: Library,
    cache: ImageCache<F>,
}

pub fn routes<F: ImageFetcher>(library: Library, cache: ImageCache<F>) -> Router {
    Router::new()
        .route("/", get(list::<F>))
        .route("/{id}", get(detail::<F>))
        .route("/{id}/image/{n}", get(image::<F>))
        .with_state(Arc::new(Exercises { library, cache }))
}

/// An exercise in a list.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Row<'a> {
    id: &'a str,
    name: &'a str,
    primary_areas: &'a [MuscleArea],
    equipment: &'a BTreeSet<ExerciseEquipment>,
    category: Category,
    level: Level,
    media_kind: MediaKind,
    thumbnail_url: Option<&'a str>,
}

impl<'a> From<&'a Exercise> for Row<'a> {
    fn from(exercise: &'a Exercise) -> Self {
        Self {
            id: &exercise.id,
            name: &exercise.name,
            primary_areas: &exercise.primary_areas,
            equipment: &exercise.equipment,
            category: exercise.category,
            level: exercise.level,
            media_kind: exercise.media_kind(),
            thumbnail_url: exercise.thumbnail_url(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Page<'a> {
    total: usize,
    limit: usize,
    offset: usize,
    items: Vec<Row<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Detail<'a> {
    #[serde(flatten)]
    exercise: &'a Exercise,
    media_kind: MediaKind,
    thumbnail_url: Option<&'a str>,
    /// Our own lessons for how the body moves in it.
    lessons: Vec<MoveLesson>,
}

fn parse<T: serde::de::DeserializeOwned>(value: &str, message: &'static str) -> Result<T, Reply> {
    serde_json::from_value(serde_json::Value::String(value.trim().to_owned()))
        .map_err(|_| (StatusCode::BAD_REQUEST, message))
}

/// Comma-separated and repeated values both add to the set.
fn parse_set<T: serde::de::DeserializeOwned + Ord>(
    set: &mut BTreeSet<T>,
    value: &str,
    message: &'static str,
) -> Result<(), Reply> {
    for part in value.split(',').filter(|part| !part.trim().is_empty()) {
        set.insert(parse(part, message)?);
    }
    Ok(())
}

fn parse_query(pairs: Vec<(String, String)>) -> Result<(ExerciseQuery, usize, usize), Reply> {
    let mut query = ExerciseQuery::default();
    let (mut limit, mut offset) = (DEFAULT_LIMIT, 0);
    let bad = |message| (StatusCode::BAD_REQUEST, message);
    for (key, value) in pairs {
        match key.as_str() {
            "q" => query.text = Some(value),
            "muscle" => query.muscle = Some(parse(&value, "Unknown muscle area.")?),
            "equipment" => parse_set(&mut query.equipment, &value, "Unknown equipment.")?,
            "category" => parse_set(&mut query.category, &value, "Unknown category.")?,
            "level" => parse_set(&mut query.level, &value, "Unknown level.")?,
            "has3d" => {
                query.has_3d = Some(match value.as_str() {
                    "true" | "1" => true,
                    "false" | "0" => false,
                    _ => return Err(bad("has3d must be true or false.")),
                })
            }
            "limit" => {
                limit = value
                    .parse()
                    .ok()
                    .filter(|limit| (1..=MAX_LIMIT).contains(limit))
                    .ok_or(bad("limit must be from 1 to 200."))?
            }
            "offset" => {
                offset = value
                    .parse()
                    .map_err(|_| bad("offset must be a whole number."))?
            }
            _ => {}
        }
    }
    Ok((query, limit, offset))
}

async fn list<F: ImageFetcher>(
    State(state): State<Arc<Exercises<F>>>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Reply> {
    let (query, limit, offset) = parse_query(pairs)?;
    let hits = search(&state.library.exercises, &query);
    let page = Page {
        total: hits.len(),
        limit,
        offset,
        items: hits
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(Row::from)
            .collect(),
    };
    Ok(Json(page).into_response())
}

async fn detail<F: ImageFetcher>(
    State(state): State<Arc<Exercises<F>>>,
    Path(id): Path<String>,
) -> Result<Response, Reply> {
    let exercise = state.library.find(&id).ok_or(NOT_FOUND)?;
    Ok(Json(Detail {
        exercise,
        media_kind: exercise.media_kind(),
        thumbnail_url: exercise.thumbnail_url(),
        lessons: lesson::for_exercise(&exercise.id),
    })
    .into_response())
}

async fn image<F: ImageFetcher>(
    State(state): State<Arc<Exercises<F>>>,
    Path((id, index)): Path<(String, String)>,
) -> Result<Response, Reply> {
    const NO_IMAGE: Reply = (StatusCode::NOT_FOUND, "No image for this exercise.");
    let index: usize = index.parse().map_err(|_| NO_IMAGE)?;
    let upstream = state.library.image_path(&id, index).ok_or(NO_IMAGE)?;
    let bytes = state.cache.get(upstream).await.ok_or(NO_IMAGE)?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use std::{
        net::{Ipv4Addr, SocketAddr},
        path::PathBuf,
    };

    use coach_core::exercises::fold;
    use sha2::{Digest, Sha256};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    use super::*;

    fn library() -> Library {
        Library::load().unwrap()
    }

    fn names(hits: &[&Exercise]) -> Vec<String> {
        hits.iter().map(|exercise| exercise.name.clone()).collect()
    }

    fn query(text: &str) -> ExerciseQuery {
        ExerciseQuery {
            text: Some(text.to_owned()),
            ..ExerciseQuery::default()
        }
    }

    #[test]
    fn committed_data_matches_the_pinned_upstream_file() {
        let normalized = free_exercise_db::DATA.replace("\r\n", "\n");
        let digest = Sha256::digest(normalized.as_bytes());
        let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        let note = include_str!("../catalog/exercises-free-exercise-db.ATTRIBUTION.md");

        assert!(note.contains(&hex), "update the SHA-256 in the note: {hex}");
        assert!(note.contains(free_exercise_db::UPSTREAM_COMMIT));
    }

    #[test]
    fn imports_the_whole_library_with_unique_ids_and_sources() {
        let library = library();
        let upstream = library
            .exercises
            .iter()
            .filter(|exercise| exercise.source.name == "free-exercise-db")
            .count();

        assert_eq!(upstream, 876);
        assert!(library.exercises.len() > 800);
        assert_eq!(library.index.len(), library.exercises.len());
        // Upstream leaves steps out for a few rows (Iron Cross, Push Press, …).
        let without_steps = library
            .exercises
            .iter()
            .filter(|exercise| exercise.instructions.is_empty())
            .count();
        assert_eq!(without_steps, 5);
        for exercise in &library.exercises {
            assert!(!exercise.name.is_empty(), "{}", exercise.id);
            assert!(!exercise.equipment.is_empty(), "{}", exercise.id);
            assert!(!exercise.source.license.is_empty(), "{}", exercise.id);
            assert!(!exercise.source.attribution.is_empty(), "{}", exercise.id);
            assert!(
                exercise
                    .id
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'),
                "{}",
                exercise.id
            );
        }
    }

    #[test]
    fn every_exercise_has_a_body_map_area_or_only_unmapped_muscles() {
        let library = library();
        let mut without_area = Vec::new();
        let mut unmapped_rows = 0;
        for exercise in &library.exercises {
            if !exercise.unmapped_muscles.is_empty() {
                unmapped_rows += 1;
            }
            for muscle in &exercise.unmapped_muscles {
                assert!(free_exercise_db::UNMAPPED_MUSCLES.contains(&muscle.as_str()));
            }
            if exercise.primary_areas.is_empty() {
                assert!(
                    exercise
                        .primary_muscles
                        .iter()
                        .all(|muscle| exercise.unmapped_muscles.contains(muscle)),
                    "{}",
                    exercise.id
                );
                without_area.push(exercise.id.as_str());
            }
        }
        eprintln!(
            "{} exercises have no primary body-map area (neck only); {unmapped_rows} list an unmapped muscle",
            without_area.len()
        );
        assert_eq!(without_area.len(), 8, "{without_area:?}");
        assert_eq!(unmapped_rows, 9);
    }

    #[test]
    fn shoulders_and_abs_follow_the_movement() {
        let library = library();
        let areas = |id: &str| library.find(id).unwrap().primary_areas.clone();

        assert_eq!(areas("face-pull"), [MuscleArea::BackDeltoids]);
        assert_eq!(
            areas("standing-military-press"),
            [MuscleArea::FrontDeltoids]
        );
        assert_eq!(areas("upright-barbell-row"), [MuscleArea::FrontDeltoids]);
        assert_eq!(
            areas("russian-twist"),
            [MuscleArea::Abs, MuscleArea::Obliques]
        );
        assert_eq!(areas("3-4-sit-up"), [MuscleArea::Abs]);
    }

    #[test]
    fn equipment_uses_the_library_ids() {
        use ExerciseEquipment::*;
        let library = library();
        let equipment = |id: &str| {
            library
                .find(id)
                .unwrap()
                .equipment
                .iter()
                .copied()
                .collect::<Vec<_>>()
        };

        assert_eq!(equipment("barbell-squat"), [Barbell, SquatRack]);
        assert_eq!(equipment("dumbbell-bench-press"), [Dumbbells, Bench]);
        assert_eq!(equipment("seated-cable-rows"), [CableStation]);
        assert_eq!(equipment("pullups"), [PullUpBar]);
        assert_eq!(equipment("pushups"), [BodyOnly]);
        assert_eq!(equipment("childs-pose"), [BodyOnly]);
        for (item, id) in [
            (SquatRack, "squatRack"),
            (CableStation, "cableStation"),
            (PullUpBar, "pullUpBar"),
            (BodyOnly, "bodyOnly"),
        ] {
            assert_eq!(serde_json::to_value(item).unwrap(), id);
        }
    }

    #[test]
    fn every_clip_leads_its_exercise_media_and_ships_with_local_attributed_files() {
        let library = library();
        let clips: Clips =
            serde_json::from_str(include_str!("../catalog/exercise-clips.json")).unwrap();
        let static_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../static");
        let shipped: Vec<(String, TechniqueVideo)> = clips
            .linked
            .into_iter()
            .map(|clip| (clip.exercise_id, clip.video))
            .chain(clips.own.into_iter().map(|own| (own.id, own.video)))
            .collect();
        assert_eq!(shipped.len(), 7);

        for (id, video) in &shipped {
            let exercise = library.find(id).unwrap();
            assert!(!video.cues.is_empty(), "{id} has no timed cues");
            match &exercise.media[0] {
                ExerciseMedia::Video3d(first) => assert_eq!(first.url, video.url, "{id}"),
                ExerciseMedia::Image(_) => panic!("{id} lost its clip"),
            }
            assert!(!exercise.primary_areas.is_empty(), "{id}");
            assert!(
                !video.credit.is_empty() && !video.license.is_empty(),
                "{id}"
            );
            for asset in [&video.url, &video.poster_url] {
                assert!(asset.starts_with("/media/fitness/"), "{asset}");
                assert!(
                    static_dir.join(asset.trim_start_matches('/')).is_file(),
                    "{asset}"
                );
            }
        }
        let squat = library.find("barbell-squat").unwrap();
        assert_eq!(squat.aliases, ["Barbell back squat"]);
        assert_eq!(squat.media_kind(), MediaKind::Video3d);
        assert_eq!(
            squat.thumbnail_url(),
            Some("/media/fitness/barbell-back-squat.jpg")
        );
        assert_eq!(squat.media.len(), 3);
        let lunge = library
            .find("alternating-lateral-lunge-with-overhead-reach")
            .unwrap();
        assert_eq!(lunge.source.name, "Personal Coach");
        assert_eq!(
            lunge.equipment.iter().collect::<Vec<_>>(),
            [&ExerciseEquipment::BodyOnly]
        );
        let has_3d = search(
            &library.exercises,
            &ExerciseQuery {
                has_3d: Some(true),
                ..ExerciseQuery::default()
            },
        );
        assert_eq!(has_3d.len(), shipped.len());
    }

    #[test]
    fn photos_are_labelled_only_where_somebody_checked_them_and_start_comes_first() {
        let library = library();
        let photos = |id: &str| -> Vec<(String, Option<MoveEnd>)> {
            library
                .find(id)
                .unwrap()
                .media
                .iter()
                .filter_map(|media| match media {
                    ExerciseMedia::Image(photo) => Some((photo.url.clone(), photo.shows)),
                    ExerciseMedia::Video3d(_) => None,
                })
                .collect()
        };
        let (start, finish) = (Some(MoveEnd::Start), Some(MoveEnd::Finish));
        assert_eq!(
            photos("hack-squat"),
            [
                (image_url("hack-squat", 0), start),
                (image_url("hack-squat", 1), finish)
            ]
        );
        // The library shows the bottom of a dip first, and the start is at the top.
        assert_eq!(
            photos("dips-triceps-version"),
            [
                (image_url("dips-triceps-version", 1), start),
                (image_url("dips-triceps-version", 0), finish)
            ]
        );
        for unlabelled in ["plank", "alternate-hammer-curl"] {
            assert!(photos(unlabelled).iter().all(|(_, shows)| shows.is_none()));
        }
    }

    #[test]
    fn every_exercise_with_a_lesson_is_in_the_library() {
        let library = library();
        for id in lesson::exercises_with_lessons() {
            assert!(library.find(id).is_some(), "{id}");
        }
        assert_eq!(
            lesson::for_exercise("barbell-deadlift"),
            [MoveLesson::Hinge, MoveLesson::Brace]
        );
        assert!(lesson::for_exercise("barbell-hip-thrust").is_empty());
    }

    #[test]
    fn common_searches_rank_the_staple_first() {
        let library = library();
        let top = |text: &str| -> Vec<String> {
            names(&search(&library.exercises, &query(text)))
                .into_iter()
                .take(5)
                .collect()
        };
        for text in [
            "squat", "bench", "row", "curl", "deadlift", "press", "pullup", "plank",
        ] {
            eprintln!("{text}: {:?}", top(text));
        }
        let squat = names(&search(&library.exercises, &query("squat")));
        assert_eq!(squat[0], "Barbell Squat");
        let position = |name: &str| squat.iter().position(|hit| hit == name).unwrap();
        assert!(position("Barbell Squat") < position("Squat Jerk"));
        assert!(position("Dumbbell Squat") < position("Squat with Chains"));
        assert_eq!(
            top("bench")[..2],
            ["Barbell Bench Press - Medium Grip", "Dumbbell Bench Press"]
        );
        assert_eq!(top("row")[0], "Seated Cable Rows");
        assert!(top("curl").contains(&"Barbell Curl".to_owned()));
        assert_eq!(top("deadlift")[0], "Barbell Deadlift");
        assert_eq!(top("press")[0], "Dumbbell Bench Press");
        for pull_up in ["pullup", "pull-up", "pull up", "Pull-Ups"] {
            assert_eq!(top(pull_up)[0], "Pullups", "{pull_up}");
            assert!(top(pull_up).contains(&"Chin-Up".to_owned()), "{pull_up}");
        }
        assert_eq!(top("chin-up")[0], "Chin-Up");
        assert_eq!(top("ohp")[0], "Standing Military Press");
        assert_eq!(top("rdl")[0], "Romanian Deadlift");
        assert_eq!(top("db bench")[0], "Dumbbell Bench Press");
        assert_eq!(top("plank")[0], "Plank");
    }

    #[test]
    fn text_search_ignores_case_and_punctuation() {
        let library = library();
        let found = |text: &str| names(&search(&library.exercises, &query(text)));

        let push = found("PUSH");
        assert!(push.len() > 10);
        assert!(fold(&push[0]).starts_with("push"), "{push:?}");
        assert!(found("push up").contains(&"Pushups".to_owned()));
        assert!(found("pushup").contains(&"Push-Up Wide".to_owned()));
        assert_eq!(found("barbell squat")[0], "Barbell Squat");
        assert!(found("curl").contains(&"Hammer Curls".to_owned()));
        assert!(found("dumbbell press").contains(&"Dumbbell Bench Press".to_owned()));
        // Aliases come from the clips' own names.
        assert_eq!(found("barbell back squat"), ["Barbell Squat"]);
        assert!(found("zzzz").is_empty());
    }

    #[test]
    fn filters_combine_and_equipment_matches_any_listed_item() {
        let library = library();
        let mut filter = ExerciseQuery {
            muscle: Some(MuscleArea::Chest),
            ..ExerciseQuery::default()
        };
        let chest = search(&library.exercises, &filter);
        assert!(chest.len() > 50);
        assert!(
            chest
                .iter()
                .all(|e| e.primary_areas.contains(&MuscleArea::Chest))
        );

        filter.equipment = [
            ExerciseEquipment::Dumbbells,
            ExerciseEquipment::CableStation,
        ]
        .into();
        let loaded = search(&library.exercises, &filter);
        assert!(loaded.len() < chest.len());
        assert!(
            loaded
                .iter()
                .any(|e| e.equipment.contains(&ExerciseEquipment::Dumbbells))
        );
        assert!(
            loaded
                .iter()
                .any(|e| e.equipment.contains(&ExerciseEquipment::CableStation))
        );
        assert!(loaded.iter().all(|e| {
            e.equipment.contains(&ExerciseEquipment::Dumbbells)
                || e.equipment.contains(&ExerciseEquipment::CableStation)
        }));

        filter.level = [Level::Beginner].into();
        let beginner = search(&library.exercises, &filter);
        assert!(!beginner.is_empty() && beginner.len() < loaded.len());
        assert!(beginner.iter().all(|e| e.level == Level::Beginner));

        let mut stretching = ExerciseQuery {
            category: [Category::Stretching].into(),
            ..ExerciseQuery::default()
        };
        assert_eq!(search(&library.exercises, &stretching).len(), 123);
        // Superman and prone hip circles are stretches with our 3D clips.
        stretching.has_3d = Some(false);
        assert_eq!(search(&library.exercises, &stretching).len(), 121);
    }

    // ---- HTTP ----

    struct Offline;

    impl ImageFetcher for Offline {
        async fn fetch(&self, _url: String) -> Result<Vec<u8>, String> {
            Err("offline".to_owned())
        }
    }

    async fn serve(name: &str) -> (SocketAddr, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "coach-exercises-{name}-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        let library = Library::load().unwrap();
        // Mounted exactly as in main.
        let app = Router::new().nest(
            "/v1/fitness/exercises",
            routes(
                library,
                ImageCache::new(root.join("media/exercise-images"), Offline),
            ),
        );
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (addr, root)
    }

    async fn get(addr: SocketAddr, path: &str) -> (u16, String, Vec<u8>) {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(
                format!("GET {path} HTTP/1.1\r\nhost: coach\r\nconnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await
            .unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).await.unwrap();
        let split = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap();
        let head = String::from_utf8(response[..split].to_vec()).unwrap();
        (
            head[9..12].parse().unwrap(),
            head,
            response[split + 4..].to_vec(),
        )
    }

    async fn get_json(addr: SocketAddr, path: &str) -> serde_json::Value {
        let (status, _, body) = get(addr, path).await;
        assert_eq!(status, 200, "{path}");
        serde_json::from_slice(&body).unwrap()
    }

    #[tokio::test]
    async fn list_pages_filters_and_returns_compact_camel_case_rows() {
        let (addr, root) = serve("list").await;

        let first = get_json(addr, "/v1/fitness/exercises?limit=2").await;
        assert!(first["total"].as_u64().unwrap() > 800);
        assert_eq!(first["items"].as_array().unwrap().len(), 2);
        let second = get_json(addr, "/v1/fitness/exercises?limit=2&offset=1").await;
        assert_eq!(second["items"][0], first["items"][1]);

        let page = get_json(
            addr,
            "/v1/fitness/exercises?q=Bench%20Press&muscle=chest&equipment=dumbbells&equipment=bench,cableStation&level=beginner&has3d=true",
        )
        .await;
        assert_eq!(page["total"], 1);
        let row = &page["items"][0];
        assert_eq!(row["id"], "dumbbell-bench-press");
        assert_eq!(row["primaryAreas"], serde_json::json!(["chest"]));
        assert_eq!(row["equipment"], serde_json::json!(["dumbbells", "bench"]));
        assert_eq!(row["mediaKind"], "video3d");
        assert_eq!(
            row["thumbnailUrl"],
            "/media/fitness/dumbbell-bench-press.jpg"
        );

        let photos = get_json(addr, "/v1/fitness/exercises?q=hammer%20curls&limit=1").await;
        assert_eq!(photos["items"][0]["mediaKind"], "images");
        assert_eq!(
            photos["items"][0]["thumbnailUrl"],
            "/v1/fitness/exercises/hammer-curls/image/0"
        );

        for bad in [
            "muscle=elbow",
            "equipment=spaceship",
            "has3d=maybe",
            "limit=0",
            "limit=500",
            "offset=-1",
        ] {
            let (status, _, _) = get(addr, &format!("/v1/fitness/exercises?{bad}")).await;
            assert_eq!(status, 400, "{bad}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn detail_has_media_in_preference_order_and_attribution() {
        let (addr, root) = serve("detail").await;

        let squat = get_json(addr, "/v1/fitness/exercises/barbell-squat").await;
        assert_eq!(squat["name"], "Barbell Squat");
        assert_eq!(squat["mediaKind"], "video3d");
        assert!(squat.get("movementIds").is_none());
        assert_eq!(squat["media"][0]["kind"], "video3d");
        assert_eq!(squat["media"][0]["license"], "CC0 1.0");
        assert_eq!(
            squat["media"][0]["cues"][1],
            serde_json::json!({ "atMs": 2650, "label": "Lower", "cue": "Bend knees and sit hips back." })
        );
        assert_eq!(squat["media"][1]["kind"], "image");
        assert_eq!(
            squat["media"][1]["url"],
            "/v1/fitness/exercises/barbell-squat/image/0"
        );
        assert_eq!(squat["source"]["sourceId"], "Barbell_Squat");
        assert_eq!(squat["source"]["license"], "Unlicense (public domain)");
        assert!(squat["instructions"].as_array().unwrap().len() > 1);

        let halo = get_json(addr, "/v1/fitness/exercises/kettlebell-halo").await;
        assert_eq!(halo["mediaKind"], "none");
        assert_eq!(halo["thumbnailUrl"], serde_json::Value::Null);

        let (status, _, _) = get(addr, "/v1/fitness/exercises/not-an-exercise").await;
        assert_eq!(status, 404);
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn images_are_served_from_the_cache_and_404_when_offline() {
        let (addr, root) = serve("images").await;
        let cached = root.join("media/exercise-images/Barbell_Squat/0.jpg");
        std::fs::create_dir_all(cached.parent().unwrap()).unwrap();
        std::fs::write(&cached, b"\xFF\xD8\xFF\xE0 cached").unwrap();

        let (status, head, body) = get(addr, "/v1/fitness/exercises/barbell-squat/image/0").await;
        assert_eq!(status, 200);
        assert_eq!(body, b"\xFF\xD8\xFF\xE0 cached");
        assert!(
            head.to_ascii_lowercase()
                .contains("content-type: image/jpeg")
        );

        for missing in [
            "/v1/fitness/exercises/barbell-squat/image/1",
            "/v1/fitness/exercises/barbell-squat/image/2",
            "/v1/fitness/exercises/barbell-squat/image/x",
            "/v1/fitness/exercises/kettlebell-halo/image/0",
            "/v1/fitness/exercises/nope/image/0",
        ] {
            let (status, _, _) = get(addr, missing).await;
            assert_eq!(status, 404, "{missing}");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
