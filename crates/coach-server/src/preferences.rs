//! App preferences: one versioned document covering the five-tab order, owner-editable
//! pantry staples and voice settings (Settings › Voice).

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use coach_core::suggest::{default_pantry_staples, normalize_pantry_staples};
use drizzle::core::expr::eq;
use serde::{Deserialize, Serialize};

use crate::storage::{
    CoachDb, DbResult, InsertAppPreferences, Schema, SelectAppPreferences, StorageError, Tx,
    UpdateAppPreferences,
};

type Reply = (StatusCode, &'static str);

pub fn routes(db: CoachDb) -> Router {
    Router::new().route("/", get(read).put(save)).with_state(db)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    Today,
    Fitness,
    Nutrition,
    Kitchen,
    Finance,
    Career,
}

const DEFAULT_TABS: [Tab; 5] = [
    Tab::Today,
    Tab::Fitness,
    Tab::Nutrition,
    Tab::Kitchen,
    Tab::Finance,
];

/// Voice input settings. The model and language are the ones Hex transcribes with; the coach
/// never changes Hex's own settings and never prepares (downloads) a model on its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VoicePrefs {
    pub enabled: bool,
    pub model: String,
    pub language: String,
}

pub const DEFAULT_VOICE_MODEL: &str = "parakeet_unified_en";

impl Default for VoicePrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            model: DEFAULT_VOICE_MODEL.to_owned(),
            language: "en".to_owned(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VoiceInput {
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    language: Option<String>,
}

/// A Hex model id (`parakeet_unified_en`, `custom-…`).
fn valid_model(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// A language code (`en`, `es`, `yue`) or `auto`.
fn valid_language(code: &str) -> bool {
    code == "auto"
        || ((2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase()))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    tab_order: Vec<Tab>,
    pantry_staples: Vec<String>,
    voice: VoicePrefs,
    /// 0 until the first save.
    version: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    #[serde(default)]
    tab_order: Option<Vec<Tab>>,
    #[serde(default)]
    pantry_staples: Option<Vec<String>>,
    /// Only the fields given change.
    #[serde(default)]
    voice: Option<VoiceInput>,
    version: u32,
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Preferences storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your settings. Try again.",
    )
}

fn validate_tabs(tabs: &[Tab]) -> Result<(), Reply> {
    if tabs.len() != 5 {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Choose exactly five tabs.",
        ));
    }
    if tabs
        .iter()
        .enumerate()
        .any(|(i, tab)| tabs[..i].contains(tab))
    {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Each tab can appear once.",
        ));
    }
    if !tabs.contains(&Tab::Today) {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Keep Today as one of the tabs.",
        ));
    }
    Ok(())
}

fn current(tx: &Tx<'_>, s: Schema) -> DbResult<Preferences> {
    let row: Option<SelectAppPreferences> = tx
        .select(())
        .from(s.app_preferences)
        .r#where(eq(s.app_preferences.id, 1))
        .get()?;
    Ok(row.map_or_else(
        || Preferences {
            tab_order: DEFAULT_TABS.to_vec(),
            pantry_staples: default_pantry_staples(),
            voice: VoicePrefs::default(),
            version: 0,
        },
        |row| Preferences {
            tab_order: row.tab_order,
            pantry_staples: row.pantry_staples,
            voice: row.voice,
            version: row.version,
        },
    ))
}

/// The preferences as the change feed sends them: `GET /v1/preferences`.
pub(crate) fn sync_record(tx: &Tx<'_>, s: Schema) -> DbResult<serde_json::Value> {
    Ok(serde_json::to_value(current(tx, s)?)?)
}

pub(crate) fn current_pantry_staples(tx: &Tx<'_>, s: Schema) -> DbResult<Vec<String>> {
    Ok(current(tx, s)?.pantry_staples)
}

pub(crate) fn current_voice(tx: &Tx<'_>, s: Schema) -> DbResult<VoicePrefs> {
    Ok(current(tx, s)?.voice)
}

async fn read(State(db): State<CoachDb>) -> Result<Json<Preferences>, Reply> {
    db.read(current).await.map(Json).map_err(unavailable)
}

/// Fails with 409 when `version` is stale, unless the saved preferences already match (a retry).
/// Omitting `tabOrder`, `pantryStaples` or `voice` (or a field of `voice`) preserves it.
async fn save(
    State(db): State<CoachDb>,
    Json(input): Json<Input>,
) -> Result<Json<Preferences>, Reply> {
    if input.tab_order.is_none() && input.pantry_staples.is_none() && input.voice.is_none() {
        return Err((
            StatusCode::UNPROCESSABLE_ENTITY,
            "Include tabOrder, pantryStaples or voice to save.",
        ));
    }
    if let Some(voice) = &input.voice {
        if voice.model.as_deref().is_some_and(|m| !valid_model(m)) {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "Choose a speech model from the list.",
            ));
        }
        if voice
            .language
            .as_deref()
            .is_some_and(|l| !valid_language(l))
        {
            return Err((
                StatusCode::UNPROCESSABLE_ENTITY,
                "Choose a language code such as en or es.",
            ));
        }
    }
    if let Some(tabs) = &input.tab_order {
        validate_tabs(tabs)?;
    }
    let next_staples = match &input.pantry_staples {
        Some(entries) => Some(
            normalize_pantry_staples(entries)
                .map_err(|msg| (StatusCode::UNPROCESSABLE_ENTITY, msg))?,
        ),
        None => None,
    };
    let next_tabs = input.tab_order;
    let next_voice = input.voice;
    let version = input.version;
    let saved = db
        .write(move |tx, s| {
            let now = current(tx, s)?;
            let tab_order = next_tabs.unwrap_or_else(|| now.tab_order.clone());
            let pantry_staples = next_staples.unwrap_or_else(|| now.pantry_staples.clone());
            let voice = match &next_voice {
                Some(change) => VoicePrefs {
                    enabled: change.enabled.unwrap_or(now.voice.enabled),
                    model: change
                        .model
                        .clone()
                        .unwrap_or_else(|| now.voice.model.clone()),
                    language: change
                        .language
                        .clone()
                        .unwrap_or_else(|| now.voice.language.clone()),
                },
                None => now.voice.clone(),
            };
            if now.version > 0
                && now.tab_order == tab_order
                && now.pantry_staples == pantry_staples
                && now.voice == voice
            {
                return Ok(Some(now));
            }
            if now.version != version {
                return Ok(None);
            }
            let prefs = s.app_preferences;
            if now.version == 0 {
                tx.insert(prefs)
                    .values([
                        InsertAppPreferences::new(1u32, tab_order, pantry_staples, voice)
                            .with_id(1),
                    ])
                    .execute()?;
            } else {
                tx.update(prefs)
                    .set(
                        UpdateAppPreferences::default()
                            .with_version(now.version + 1)
                            .with_tab_order(tab_order)
                            .with_pantry_staples(pantry_staples)
                            .with_voice(voice),
                    )
                    .r#where(eq(prefs.id, 1))
                    .execute()?;
            }
            crate::sync::touch(
                tx,
                s,
                coach_core::sync::EntityType::AppPreferences,
                coach_core::sync::SINGLETON_ID,
            )?;
            current(tx, s).map(Some)
        })
        .await
        .map_err(unavailable)?;
    saved.map(Json).ok_or((
        StatusCode::CONFLICT,
        "Your preferences changed in another window. Reload before saving.",
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::foods::tests::temp_db;

    pub(crate) async fn put(db: &CoachDb, input: Value) -> Result<Value, StatusCode> {
        save(
            State(db.clone()),
            Json(serde_json::from_value(input).unwrap()),
        )
        .await
        .map(|Json(saved)| serde_json::to_value(saved).unwrap())
        .map_err(|reply| reply.0)
    }

    #[tokio::test]
    async fn tab_order_and_pantry_staples_default_validate_and_reject_stale_versions() {
        let (db, path) = temp_db("preferences");
        let Json(first) = read(State(db.clone())).await.unwrap();
        assert_eq!(
            serde_json::to_value(&first).unwrap(),
            json!({
                "tabOrder": ["today", "fitness", "nutrition", "kitchen", "finance"],
                "pantryStaples": ["water", "salt", "black pepper"],
                "voice": {"enabled": true, "model": "parakeet_unified_en", "language": "en"},
                "version": 0
            })
        );

        assert_eq!(
            put(&db, json!({"version": 0})).await,
            Err(StatusCode::UNPROCESSABLE_ENTITY),
            "empty update is refused"
        );

        for bad in [
            json!(["today", "fitness", "nutrition", "kitchen"]),
            json!([
                "today",
                "fitness",
                "nutrition",
                "kitchen",
                "finance",
                "career"
            ]),
            json!(["today", "fitness", "fitness", "kitchen", "finance"]),
            json!(["career", "fitness", "nutrition", "kitchen", "finance"]),
        ] {
            assert_eq!(
                put(&db, json!({"tabOrder": bad, "version": 0})).await,
                Err(StatusCode::UNPROCESSABLE_ENTITY)
            );
        }
        for bad_staples in [
            json!([""]),
            json!(["   "]),
            json!(["(optional)"]),
            json!(["a".repeat(81)]),
        ] {
            assert_eq!(
                put(&db, json!({"pantryStaples": bad_staples, "version": 0})).await,
                Err(StatusCode::UNPROCESSABLE_ENTITY)
            );
        }
        let unknown: Result<Input, _> = serde_json::from_value(
            json!({"tabOrder": ["today", "fitness", "nutrition", "kitchen", "settings"], "version": 0}),
        );
        assert!(unknown.is_err(), "unknown tabs are refused");

        // Saving only tabOrder keeps default pantryStaples.
        let career = json!({"tabOrder": ["today", "career", "fitness", "nutrition", "kitchen"], "version": 0});
        let saved = put(&db, career.clone()).await.unwrap();
        assert_eq!(saved["version"], 1);
        assert_eq!(saved["tabOrder"][1], "career");
        assert_eq!(
            saved["pantryStaples"],
            json!(["water", "salt", "black pepper"])
        );
        assert_eq!(
            put(&db, career).await.unwrap()["version"],
            1,
            "a retry succeeds without a new version"
        );
        assert_eq!(
            put(
                &db,
                json!({"tabOrder": ["today", "fitness", "nutrition", "kitchen", "finance"], "version": 0})
            )
            .await,
            Err(StatusCode::CONFLICT)
        );

        // Saving only pantryStaples preserves tabOrder, trims, and deduplicates by match key.
        let staples_only = json!({
            "pantryStaples": ["  water ", "Kosher Salt", "kosher salt", "olive oil"],
            "version": 1
        });
        let saved = put(&db, staples_only.clone()).await.unwrap();
        assert_eq!(saved["version"], 2);
        assert_eq!(saved["tabOrder"][1], "career");
        assert_eq!(
            saved["pantryStaples"],
            json!(["water", "Kosher Salt", "olive oil"])
        );
        assert_eq!(
            put(&db, staples_only).await.unwrap()["version"],
            2,
            "retrying the same staples succeeds without bumping version"
        );

        // Empty pantryStaples list is valid and clears all staples.
        let cleared = put(
            &db,
            json!({
                "tabOrder": ["fitness", "today", "nutrition", "kitchen", "finance"],
                "pantryStaples": [],
                "version": 2
            }),
        )
        .await
        .unwrap();
        assert_eq!(cleared["version"], 3);
        assert_eq!(cleared["pantryStaples"], json!([]));

        // Voice: partial, validated, and kept by saves that leave it out.
        for bad in [
            json!({"model": "Parakeet!"}),
            json!({"language": "english"}),
            json!({"speed": 2}),
        ] {
            let result = serde_json::from_value::<Input>(json!({"voice": bad, "version": 3}));
            if let Ok(input) = result {
                assert_eq!(
                    save(State(db.clone()), Json(input))
                        .await
                        .map(|_| ())
                        .unwrap_err()
                        .0,
                    StatusCode::UNPROCESSABLE_ENTITY
                );
            }
        }
        let voice = put(
            &db,
            json!({"voice": {"enabled": false, "language": "es"}, "version": 3}),
        )
        .await
        .unwrap();
        assert_eq!(
            (&voice["version"], &voice["voice"]),
            (
                &json!(4),
                &json!({"enabled": false, "model": "parakeet_unified_en", "language": "es"})
            )
        );
        let tabs_only = put(
            &db,
            json!({"tabOrder": ["today", "fitness", "nutrition", "kitchen", "finance"], "version": 4}),
        )
        .await
        .unwrap();
        assert_eq!(tabs_only["voice"]["enabled"], false, "voice kept");

        let Json(read_back) = read(State(db.clone())).await.unwrap();
        assert_eq!(read_back.version, 5);
        assert_eq!(read_back.tab_order[0], Tab::Today);
        assert!(read_back.pantry_staples.is_empty());
        assert_eq!(read_back.voice.language, "es");
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
