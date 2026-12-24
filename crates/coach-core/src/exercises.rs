//! Exercise library: reference content for browsing and technique. `training` builds
//! sessions from it.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Equipment ids used by the library and by the places in a training plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExerciseEquipment {
    Barbell,
    Dumbbells,
    Kettlebell,
    CableStation,
    Machine,
    Bands,
    Bench,
    PullUpBar,
    SquatRack,
    BodyOnly,
    EzBar,
    MedicineBall,
    ExerciseBall,
    FoamRoll,
    Other,
    /// A place can have a mat even when an exercise can be done on the floor without one.
    YogaMat,
    /// Record the actual equipment without treating it as a standard barbell.
    PlasticBarbell,
    /// Added to bodyweight moves; no library exercise asks for one.
    WeightedVest,
    /// Something that holds the owner's weight at sitting height: for raised push-ups and
    /// single-leg moves, not for a bench press. A `Bench` does all it does.
    SturdyChair,
}

/// Body-map regions for the muscle diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MuscleArea {
    Trapezius,
    UpperBack,
    LowerBack,
    Chest,
    Biceps,
    Triceps,
    Forearm,
    BackDeltoids,
    FrontDeltoids,
    Abs,
    Obliques,
    Adductor,
    Hamstring,
    Quadriceps,
    Abductors,
    Calves,
    Gluteal,
}

/// One of our own 3D technique clips.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TechniqueVideo {
    pub title: String,
    pub url: String,
    #[serde(default = "mp4_type")]
    pub media_type: String,
    pub poster_url: String,
    pub credit: String,
    pub source_url: String,
    pub license: String,
    pub license_url: String,
    /// Short instructions at verified positions in this exact clip.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cues: Vec<TechniqueCue>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TechniqueCue {
    pub at_ms: u32,
    pub label: String,
    pub cue: String,
}

fn mp4_type() -> String {
    "video/mp4".to_owned()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Strength,
    Stretching,
    Cardio,
    Plyometrics,
    Powerlifting,
    OlympicWeightlifting,
    Strongman,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Force {
    Push,
    Pull,
    Static,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Beginner,
    Intermediate,
    Expert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mechanic {
    Compound,
    Isolation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Video3d,
    Images,
    None,
}

/// Ordered by preference: our 3D clip first, then source photos. Empty means body map only.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExerciseMedia {
    Video3d(TechniqueVideo),
    Image(ImageMedia),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageMedia {
    pub url: String,
    pub source_url: String,
    pub credit: String,
    pub license: String,
    pub license_url: String,
    /// Which end of the movement it shows, for photos somebody checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shows: Option<MoveEnd>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MoveEnd {
    Start,
    Finish,
}

/// Where an exercise's text and data came from. Sources with per-entry licences (wger) fill
/// `license` and `attribution` per exercise.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExerciseSource {
    pub name: String,
    pub source_id: String,
    pub url: String,
    pub license: String,
    pub license_url: String,
    pub attribution: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Exercise {
    pub id: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub category: Category,
    pub force: Option<Force>,
    pub level: Level,
    pub mechanic: Option<Mechanic>,
    pub equipment: BTreeSet<ExerciseEquipment>,
    pub primary_muscles: Vec<String>,
    pub secondary_muscles: Vec<String>,
    pub primary_areas: Vec<MuscleArea>,
    pub secondary_areas: Vec<MuscleArea>,
    /// Source muscle names with no body-map area (for example the neck).
    pub unmapped_muscles: Vec<String>,
    pub instructions: Vec<String>,
    pub media: Vec<ExerciseMedia>,
    pub source: ExerciseSource,
}

impl Exercise {
    pub fn media_kind(&self) -> MediaKind {
        match self.media.first() {
            Some(ExerciseMedia::Video3d(_)) => MediaKind::Video3d,
            Some(ExerciseMedia::Image(_)) => MediaKind::Images,
            None => MediaKind::None,
        }
    }

    pub fn thumbnail_url(&self) -> Option<&str> {
        match self.media.first()? {
            ExerciseMedia::Video3d(video) => Some(&video.poster_url),
            ExerciseMedia::Image(image) => Some(&image.url),
        }
    }
}

/// Browse filters. Empty sets and `None` don't filter; several values in one set match any.
#[derive(Debug, Default)]
pub struct ExerciseQuery {
    pub text: Option<String>,
    /// Matches primary areas only.
    pub muscle: Option<MuscleArea>,
    pub equipment: BTreeSet<ExerciseEquipment>,
    pub category: BTreeSet<Category>,
    pub level: BTreeSet<Level>,
    pub has_3d: Option<bool>,
}

// ---- Search ----

/// Abbreviations rewritten to whole words in queries and names before matching.
pub const SEARCH_ALIASES: &[(&str, &[&str])] = &[
    ("db", &["dumbbell"]),
    ("bb", &["barbell"]),
    ("kb", &["kettlebell"]),
    ("rdl", &["romanian", "deadlift"]),
    ("ohp", &["overhead", "press"]),
];

/// Two-word spellings joined into one word after aliases and plurals, so "pull-up",
/// "pull up", "pullup" and "Pullups" are the same token.
pub const COMPOUND_WORDS: &[(&str, &str, &str)] = &[
    ("pull", "up", "pullup"),
    ("chin", "up", "chinup"),
    ("push", "up", "pushup"),
    ("sit", "up", "situp"),
    ("pull", "down", "pulldown"),
    ("push", "down", "pushdown"),
];

/// Whole queries also searched as another movement, ranked after the query as typed: a
/// pull-up search lists chin-ups after every pull-up, and "bench" means the bench press
/// before anything else done on a bench.
pub const QUERY_ALTERNATIVES: &[(&[&str], &[&str])] = &[
    (&["bench"], &["bench", "press"]),
    (&["pullup"], &["chinup"]),
    (&["chinup"], &["pullup"]),
];

/// Words that name a movement. A name's primary movement word is the last of these before
/// any qualifier ("Barbell Squat" → squat, "Squat Jerk" → jerk, "Push Up to Side Plank" →
/// pushup); a name without one matches only by prefix or coverage.
const PRIMARY_MOVEMENT_WORDS: &[&str] = &[
    "squat",
    "deadlift",
    "press",
    "row",
    "curl",
    "lunge",
    "plank",
    "dip",
    "pullup",
    "chinup",
    "pushup",
    "situp",
    "pulldown",
    "pushdown",
    "pull",
    "raise",
    "fly",
    "flye",
    "extension",
    "crunch",
    "shrug",
    "bridge",
    "thrust",
    "clean",
    "snatch",
    "jerk",
    "swing",
    "rollout",
    "crossover",
    "step",
    "jump",
    "sprint",
    "hop",
    "walk",
    "carry",
    "slam",
    "throw",
    "stretch",
    "hold",
    "kick",
    "twist",
    "chop",
    "rotation",
    "morning",
    "pullover",
    "kickback",
    "superman",
];

/// Words that start a qualifier after the movement ("Romanian Deadlift from Deficit").
const QUALIFIER_WORDS: &[&str] = &[
    "with", "on", "in", "to", "from", "off", "against", "behind", "over", "for",
];

/// How a name or alias matches the query, best first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MatchTier {
    /// Every word matches, nothing else in the name.
    Exact,
    /// The name's primary movement word is in the query, every query word is in the name,
    /// and the name ends with the movement ("Barbell Squat" for "squat").
    Movement,
    /// As `Movement`, with a qualifier after it ("Squat with Bands", "Bench Press -
    /// Powerlifting").
    QualifiedMovement,
    /// The name starts with the query; the last query word may be unfinished ("Squat Jerk"
    /// for "squat", "Barbell Sq" for "barbell sq").
    Prefix,
    /// Every query word starts a word in the name, in any order.
    Coverage,
}

/// Filters, then orders deterministically.
///
/// With a text query, each name and alias is matched against the query and its
/// `QUERY_ALTERNATIVES`, keeping the best, and hits are ordered by:
/// 1. `MatchTier`: exact name, then the primary movement word (plain names before qualified
///    ones), then prefix, then token coverage;
/// 2. query words matched only as the start of a longer word (fewer first);
/// 3. the query as typed before an alternative;
/// 4. our 3D clip, then photos, then none;
/// 5. level beginner or intermediate before expert;
/// 6. fewer equipment items;
/// 7. folded name, then id.
///
/// Without a text query, hits are ordered by folded name, then id.
pub fn search<'a>(library: &'a [Exercise], query: &ExerciseQuery) -> Vec<&'a Exercise> {
    let alternatives = query
        .text
        .as_deref()
        .map(query_alternatives)
        .filter(|alternatives| !alternatives.is_empty());
    let mut hits: Vec<_> = library
        .iter()
        .filter(|exercise| {
            query
                .muscle
                .is_none_or(|area| exercise.primary_areas.contains(&area))
                && (query.equipment.is_empty() || !query.equipment.is_disjoint(&exercise.equipment))
                && (query.category.is_empty() || query.category.contains(&exercise.category))
                && (query.level.is_empty() || query.level.contains(&exercise.level))
                && query
                    .has_3d
                    .is_none_or(|has| has == (exercise.media_kind() == MediaKind::Video3d))
        })
        .filter_map(|exercise| {
            let relevance = match &alternatives {
                Some(alternatives) => Some(best_match(exercise, alternatives)?),
                None => None,
            };
            Some((
                SearchRankKey {
                    quality: relevance.map(|relevance| Quality {
                        relevance,
                        media_rank: match exercise.media_kind() {
                            MediaKind::Video3d => 0,
                            MediaKind::Images => 1,
                            MediaKind::None => 2,
                        },
                        expert: exercise.level == Level::Expert,
                        equipment_count: exercise.equipment.len(),
                    }),
                    folded_name: fold(&exercise.name),
                    id: &exercise.id,
                },
                exercise,
            ))
        })
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0));
    hits.into_iter().map(|(_, exercise)| exercise).collect()
}

/// `(tier, words matched only by prefix, alternative index)`.
type Relevance = (MatchTier, usize, usize);

/// Steps 1–6 of the text ranking; absent without a text query.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Quality {
    relevance: Relevance,
    media_rank: u8,
    expert: bool,
    equipment_count: usize,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SearchRankKey<'a> {
    quality: Option<Quality>,
    folded_name: String,
    id: &'a str,
}

/// The query's words, then each alternative that applies.
fn query_alternatives(text: &str) -> Vec<Vec<String>> {
    let tokens = canonical_tokens(&fold(text));
    if tokens.is_empty() {
        return Vec::new();
    }
    let extra = QUERY_ALTERNATIVES
        .iter()
        .filter(|(from, _)| tokens.iter().map(String::as_str).eq(from.iter().copied()))
        .map(|(_, to)| to.iter().map(|word| (*word).to_owned()).collect());
    std::iter::once(tokens.clone()).chain(extra).collect()
}

fn best_match(exercise: &Exercise, alternatives: &[Vec<String>]) -> Option<Relevance> {
    std::iter::once(&exercise.name)
        .chain(&exercise.aliases)
        .map(|label| NameWords::new(label))
        .flat_map(|name| {
            alternatives
                .iter()
                .enumerate()
                .filter_map(move |(index, query)| {
                    let (tier, partial) = name.match_tier(query)?;
                    Some((tier, partial, index))
                })
                .collect::<Vec<_>>()
        })
        .min()
}

/// A name or alias split for matching.
struct NameWords {
    words: Vec<String>,
    /// The primary movement word, if the name has one.
    head: Option<String>,
    /// The movement word is the last word and nothing qualifies it.
    plain: bool,
}

impl NameWords {
    fn new(label: &str) -> Self {
        let words = canonical_tokens(&fold(label));
        // Text after " - ", "," or "(" qualifies the movement ("Bench Press - Powerlifting").
        let base_end = [" - ", ",", "("]
            .iter()
            .filter_map(|separator| label.find(separator))
            .min()
            .unwrap_or(label.len());
        let mut core = canonical_tokens(&fold(&label[..base_end]));
        if let Some(cut) = core
            .iter()
            .skip(1)
            .position(|word| QUALIFIER_WORDS.contains(&word.as_str()))
        {
            core.truncate(cut + 1);
        }
        let head_at = core
            .iter()
            .rposition(|word| PRIMARY_MOVEMENT_WORDS.contains(&word.as_str()));
        let head = head_at.map(|at| core[at].clone());
        let plain = head_at.is_some_and(|at| at + 1 == core.len()) && core.len() == words.len();
        Self { words, head, plain }
    }

    fn match_tier(&self, query: &[String]) -> Option<(MatchTier, usize)> {
        let whole = |word: &String| self.words.contains(word);
        let starts = |word: &String| self.words.iter().any(|w| w.starts_with(word.as_str()));
        if self.words == query {
            return Some((MatchTier::Exact, 0));
        }
        if query.iter().all(whole) && self.head.as_ref().is_some_and(|head| query.contains(head)) {
            let tier = if self.plain {
                MatchTier::Movement
            } else {
                MatchTier::QualifiedMovement
            };
            return Some((tier, 0));
        }
        let partial = query.iter().filter(|word| !whole(word)).count();
        let (last, leading) = query.split_last()?;
        if self.words.len() >= query.len()
            && self.words[..leading.len()] == *leading
            && self.words[leading.len()].starts_with(last.as_str())
        {
            return Some((MatchTier::Prefix, partial));
        }
        query
            .iter()
            .all(starts)
            .then_some((MatchTier::Coverage, partial))
    }
}

/// Plural "s"/"es" removed from words longer than three letters ("rows", "presses"), and
/// "ups"/"downs" from compound spellings.
fn stem_word(word: &str) -> &str {
    match word {
        "ups" => return "up",
        "downs" => return "down",
        _ => {}
    }
    if word.len() > 3
        && let Some(base) = word.strip_suffix("es")
        && (base.ends_with("ss")
            || base.ends_with("sh")
            || base.ends_with("ch")
            || base.ends_with('x'))
    {
        return base;
    }
    if word.len() > 3
        && !word.ends_with("ss")
        && let Some(base) = word.strip_suffix('s')
    {
        return base;
    }
    word
}

/// Folded words with `SEARCH_ALIASES` expanded, plurals stemmed and `COMPOUND_WORDS` joined.
pub fn canonical_tokens(folded: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in folded.split(' ').filter(|word| !word.is_empty()) {
        match SEARCH_ALIASES.iter().find(|(alias, _)| *alias == word) {
            Some((_, expanded)) => words.extend(expanded.iter().map(|part| (*part).to_owned())),
            None => words.push(stem_word(word).to_owned()),
        }
    }
    let mut joined: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        let compound = joined.last().and_then(|previous| {
            COMPOUND_WORDS
                .iter()
                .find(|(first, second, _)| previous == first && word == *second)
        });
        match compound {
            Some((_, _, whole)) => {
                joined.pop();
                joined.push((*whole).to_owned());
            }
            None => joined.push(word),
        }
    }
    joined
}

/// Lowercase words separated by single spaces, punctuation removed.
pub fn fold(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub(
        id: &str,
        name: &str,
        level: Level,
        equipment: &[ExerciseEquipment],
        media: MediaKind,
    ) -> Exercise {
        Exercise {
            id: id.to_owned(),
            name: name.to_owned(),
            aliases: Vec::new(),
            category: Category::Strength,
            force: None,
            level,
            mechanic: Some(Mechanic::Compound),
            equipment: equipment.iter().copied().collect(),
            primary_muscles: Vec::new(),
            secondary_muscles: Vec::new(),
            primary_areas: vec![MuscleArea::Quadriceps],
            secondary_areas: Vec::new(),
            unmapped_muscles: Vec::new(),
            instructions: Vec::new(),
            media: match media {
                MediaKind::Video3d => vec![ExerciseMedia::Video3d(TechniqueVideo {
                    title: String::new(),
                    url: String::new(),
                    media_type: String::new(),
                    poster_url: String::new(),
                    credit: String::new(),
                    source_url: String::new(),
                    license: String::new(),
                    license_url: String::new(),
                    cues: Vec::new(),
                })],
                MediaKind::Images => vec![ExerciseMedia::Image(ImageMedia {
                    url: String::new(),
                    source_url: String::new(),
                    credit: String::new(),
                    license: String::new(),
                    license_url: String::new(),
                    shows: None,
                })],
                MediaKind::None => Vec::new(),
            },
            source: ExerciseSource {
                name: String::new(),
                source_id: String::new(),
                url: String::new(),
                license: String::new(),
                license_url: String::new(),
                attribution: String::new(),
            },
        }
    }

    #[test]
    fn folding_ignores_case_and_punctuation() {
        assert_eq!(fold("Push-Ups - Close  Triceps"), "push ups close triceps");
        assert_eq!(fold("3/4 Sit-Up"), "3 4 sit up");
    }

    #[test]
    fn search_ranks_exact_then_movement_then_prefix_then_coverage() {
        use ExerciseEquipment::*;
        let with_alias = |mut exercise: Exercise, alias: &str| {
            exercise.aliases.push(alias.to_owned());
            exercise
        };
        let library = vec![
            stub(
                "squat-jerk",
                "Squat Jerk",
                Level::Expert,
                &[Barbell],
                MediaKind::Images,
            ),
            stub(
                "barbell-squat",
                "Barbell Squat",
                Level::Beginner,
                &[Barbell, SquatRack],
                MediaKind::Video3d,
            ),
            stub(
                "dumbbell-squat",
                "Dumbbell Squat",
                Level::Beginner,
                &[Dumbbells],
                MediaKind::Images,
            ),
            stub(
                "squat-with-bands",
                "Squat with Bands",
                Level::Intermediate,
                &[Barbell, SquatRack],
                MediaKind::Images,
            ),
            stub(
                "romanian-deadlift",
                "Romanian Deadlift",
                Level::Intermediate,
                &[Barbell],
                MediaKind::Images,
            ),
            stub(
                "pullups",
                "Pullups",
                Level::Beginner,
                &[PullUpBar],
                MediaKind::Images,
            ),
            stub(
                "chin-up",
                "Chin-Up",
                Level::Beginner,
                &[PullUpBar],
                MediaKind::Images,
            ),
            stub(
                "v-bar-pullup",
                "V-Bar Pullup",
                Level::Beginner,
                &[PullUpBar],
                MediaKind::Images,
            ),
            stub(
                "dumbbell-bench-press",
                "Dumbbell Bench Press",
                Level::Beginner,
                &[Dumbbells, Bench],
                MediaKind::Video3d,
            ),
            with_alias(
                stub(
                    "barbell-bench-press-medium-grip",
                    "Barbell Bench Press - Medium Grip",
                    Level::Beginner,
                    &[Barbell, Bench],
                    MediaKind::Images,
                ),
                "Bench Press",
            ),
            stub(
                "bench-dips",
                "Bench Dips",
                Level::Beginner,
                &[Bench],
                MediaKind::Images,
            ),
            with_alias(
                stub(
                    "standing-military-press",
                    "Standing Military Press",
                    Level::Beginner,
                    &[Barbell],
                    MediaKind::Images,
                ),
                "Overhead Press",
            ),
            stub(
                "smith-machine-overhead-shoulder-press",
                "Smith Machine Overhead Shoulder Press",
                Level::Beginner,
                &[Machine],
                MediaKind::Images,
            ),
            stub(
                "plank",
                "Plank",
                Level::Beginner,
                &[BodyOnly],
                MediaKind::Images,
            ),
            stub(
                "push-up-to-side-plank",
                "Push Up to Side Plank",
                Level::Beginner,
                &[BodyOnly],
                MediaKind::Images,
            ),
        ];
        let names = |q: &str| -> Vec<&str> {
            search(
                &library,
                &ExerciseQuery {
                    text: Some(q.to_owned()),
                    ..ExerciseQuery::default()
                },
            )
            .into_iter()
            .map(|e| e.name.as_str())
            .collect()
        };

        // Plain movement names, then qualified ones, then names that only start with it.
        let squat = [
            "Barbell Squat",
            "Dumbbell Squat",
            "Squat with Bands",
            "Squat Jerk",
        ];
        assert_eq!(names("squat"), squat);
        assert_eq!(names("Squats"), squat);
        assert_eq!(names("barbell sq"), ["Barbell Squat"]);
        assert_eq!(names("rdl"), ["Romanian Deadlift"]);
        assert_eq!(names("db bench"), ["Dumbbell Bench Press"]);
        assert_eq!(
            names("bench"),
            [
                "Barbell Bench Press - Medium Grip",
                "Dumbbell Bench Press",
                "Bench Dips"
            ]
        );
        for pull_up in ["pullup", "pull-up", "pull up", "Pull-Ups"] {
            assert_eq!(
                names(pull_up),
                ["Pullups", "Chin-Up", "V-Bar Pullup"],
                "{pull_up}"
            );
        }
        assert_eq!(names("chin-up"), ["Chin-Up", "Pullups", "V-Bar Pullup"]);
        assert_eq!(
            names("ohp"),
            [
                "Standing Military Press",
                "Smith Machine Overhead Shoulder Press"
            ]
        );
        assert_eq!(names("plank"), ["Plank", "Push Up to Side Plank"]);
        assert!(names("zzzz").is_empty());
        // Punctuation alone is no query: everything, by name.
        assert_eq!(names(" - ").len(), library.len());
        assert_eq!(names(" - ")[0], "Barbell Bench Press - Medium Grip");
    }

    #[test]
    fn canonical_tokens_expand_aliases_join_compounds_and_drop_plurals() {
        assert_eq!(canonical_tokens("db rows"), ["dumbbell", "row"]);
        assert_eq!(canonical_tokens("push ups"), ["pushup"]);
        assert_eq!(canonical_tokens("lat pulldowns"), ["lat", "pulldown"]);
        assert_eq!(canonical_tokens("rdl"), ["romanian", "deadlift"]);
        assert_eq!(canonical_tokens("bench presses"), ["bench", "press"]);
        assert_eq!(canonical_tokens("abs"), ["abs"]);
    }
}
