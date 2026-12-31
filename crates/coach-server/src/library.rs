//! Library data sources and background runtime loaders (`GET /v1/library`,
//! `POST /v1/library/refresh`, `PATCH /v1/library/sources/{id}`).
//!
//! All recipe sources ingest through [`crate::recipes::store::ingest_draft`] so deduplication,
//! dish grouping, and provenance tracking apply uniformly across built-in catalog recipes,
//! URL imports, TheMealDB (personal use, default key `"1"`), and archived public-domain USDA
//! MyPlate original HTML pages.

pub mod fdc;
pub mod mealdb;
pub mod myplate;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use drizzle::core::{
    asc,
    expr::{and, eq},
};
use serde::{Deserialize, Serialize};

use crate::{
    foods::valid_request_id,
    recipes::fetch::PageFetcher,
    storage::{
        CoachDb, InsertDataSource, SelectDataSource, SelectRecipeSource, StorageError,
        UpdateDataSource, now, nullable, set_nullable,
    },
};

type Reply = (StatusCode, String);

struct SourceSpec {
    id: &'static str,
    kind: &'static str,
    name: &'static str,
    credit: &'static str,
    credit_url: Option<&'static str>,
    license: &'static str,
    default_enabled: bool,
    locked_enabled: bool,
    refreshable: bool,
    autoload: bool,
    /// What it downloads, in megabytes, as of December 2026. The owner is told before.
    megabytes: Option<f64>,
}

const SOURCES: &[SourceSpec] = &[
    SourceSpec {
        id: "coach",
        kind: "recipes",
        name: "Built-in catalog",
        credit: "Personal Coach (original)",
        credit_url: None,
        license: "Original",
        default_enabled: true,
        locked_enabled: true,
        refreshable: false,
        autoload: false,
        megabytes: None,
    },
    SourceSpec {
        id: "import",
        kind: "recipes",
        name: "Imported URLs",
        credit: "Original recipe authors",
        credit_url: None,
        license: "Personal use",
        default_enabled: true,
        locked_enabled: true,
        refreshable: false,
        autoload: false,
        megabytes: None,
    },
    SourceSpec {
        id: "owner",
        kind: "recipes",
        name: "My variations",
        credit: "Personal Coach owner",
        credit_url: None,
        license: "Personal",
        default_enabled: true,
        locked_enabled: true,
        refreshable: false,
        autoload: false,
        megabytes: None,
    },
    SourceSpec {
        id: "themealdb",
        kind: "recipes",
        name: "TheMealDB",
        credit: "TheMealDB (personal use)",
        credit_url: Some("https://www.themealdb.com"),
        license: "TheMealDB personal-use API",
        default_enabled: true,
        locked_enabled: false,
        refreshable: true,
        autoload: true,
        megabytes: None,
    },
    SourceSpec {
        id: "myplate",
        kind: "recipes",
        name: "USDA MyPlate Kitchen",
        credit: "USDA MyPlate Kitchen (public domain)",
        credit_url: Some("https://www.myplate.gov"),
        license: "Public domain (17 U.S.C. § 105)",
        // Disabled by default and never autoloaded: enabling and refreshing stays an explicit
        // owner action (PATCH enabled + POST /v1/library/refresh).
        default_enabled: false,
        locked_enabled: false,
        refreshable: true,
        autoload: false,
        megabytes: None,
    },
    // USDA FoodData Central (CC0): downloaded only after the owner enables a source and
    // refreshes it (PATCH enabled + POST /v1/library/refresh); never autoloaded.
    SourceSpec {
        id: "fdcFoundation",
        kind: "foods",
        name: "USDA FoodData Central Foundation",
        credit: FDC_CREDIT,
        credit_url: Some("https://fdc.nal.usda.gov"),
        license: "CC0 1.0",
        default_enabled: false,
        locked_enabled: false,
        refreshable: true,
        autoload: false,
        megabytes: Some(0.7),
    },
    SourceSpec {
        id: "fdcSrLegacy",
        kind: "foods",
        name: "USDA FoodData Central SR Legacy",
        credit: FDC_CREDIT,
        credit_url: Some("https://fdc.nal.usda.gov"),
        license: "CC0 1.0",
        default_enabled: false,
        locked_enabled: false,
        refreshable: true,
        autoload: false,
        megabytes: Some(13.5),
    },
];

const FDC_CREDIT: &str = "U.S. Department of Agriculture, Agricultural Research Service. \
FoodData Central, 2026. fdc.nal.usda.gov.";

fn find_spec(id: &str) -> Option<&'static SourceSpec> {
    SOURCES.iter().find(|s| s.id == id)
}

pub const AUTOLOAD_ENV: &str = "COACH_LIBRARY_AUTOLOAD";

pub fn autoload_enabled() -> bool {
    let val = std::env::var(AUTOLOAD_ENV).ok();
    autoload_enabled_from(val.as_deref())
}

pub fn autoload_enabled_from(value: Option<&str>) -> bool {
    let Some(raw) = value else {
        return true;
    };
    !matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "0" | "false" | "no" | "off"
    )
}

#[derive(Clone)]
struct RefreshReceipt {
    body: String,
    response: RefreshResponse,
}

#[derive(Clone)]
pub struct Library {
    db: CoachDb,
    images: PathBuf,
    fetcher: Arc<dyn PageFetcher>,
    mealdb: mealdb::MealdbSyncConfig,
    myplate_dir: Option<PathBuf>,
    myplate_wayback: myplate::WaybackSyncConfig,
    fdc: fdc::FdcConfig,
    refresh_receipts: Arc<Mutex<HashMap<String, RefreshReceipt>>>,
    running: Running,
}

/// The sources being refreshed now. `data_source.status` alone can't say: on a full disk a
/// refresh can't save that it ended.
#[derive(Clone, Default)]
struct Running(Arc<Mutex<HashSet<String>>>);

/// A source counts as running until its claim is dropped, however its refresh ends.
struct Claim {
    source_id: String,
    running: Running,
}

impl Running {
    /// Claims every source, or none of them when some are running already.
    fn claim(&self, source_ids: &[String]) -> Result<Vec<Claim>, Vec<String>> {
        let mut running = self.0.lock().unwrap();
        let taken: Vec<String> = source_ids
            .iter()
            .filter(|id| running.contains(*id))
            .cloned()
            .collect();
        if !taken.is_empty() {
            return Err(taken);
        }
        running.extend(source_ids.iter().cloned());
        Ok(source_ids
            .iter()
            .map(|id| Claim {
                source_id: id.clone(),
                running: self.clone(),
            })
            .collect())
    }

    fn now(&self) -> HashSet<String> {
        self.0.lock().unwrap().clone()
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.running.0.lock().unwrap().remove(&self.source_id);
    }
}

/// Per-source loader settings.
pub struct LoaderConfig {
    pub mealdb: mealdb::MealdbSyncConfig,
    pub myplate_dir: Option<PathBuf>,
    pub myplate_wayback: myplate::WaybackSyncConfig,
    pub fdc: fdc::FdcConfig,
}

impl Library {
    /// `downloads` holds FoodData Central zips while they load.
    pub fn new(
        db: CoachDb,
        images: PathBuf,
        downloads: PathBuf,
        fetcher: impl PageFetcher,
    ) -> Result<Self, StorageError> {
        Self::with_config(
            db,
            images,
            Arc::new(fetcher),
            LoaderConfig {
                mealdb: mealdb::MealdbSyncConfig::from_env(),
                myplate_dir: myplate::archive_dir_from_env(),
                myplate_wayback: myplate::WaybackSyncConfig::from_env(),
                fdc: fdc::FdcConfig::from_env(downloads),
            },
        )
    }

    pub fn with_config(
        db: CoachDb,
        images: PathBuf,
        fetcher: Arc<dyn PageFetcher>,
        config: LoaderConfig,
    ) -> Result<Self, StorageError> {
        let LoaderConfig {
            mealdb,
            myplate_dir,
            myplate_wayback,
            fdc,
        } = config;
        db.write_sync(|tx, s| {
            let existing: Vec<SelectDataSource> = tx.select(()).from(s.data_source).all()?;
            let existing_map: HashMap<String, SelectDataSource> =
                existing.into_iter().map(|r| (r.id.clone(), r)).collect();

            for spec in SOURCES {
                if let Some(row) = existing_map.get(spec.id) {
                    if row.status == "running" {
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_status("interrupted")
                                    .with_finished_at(set_nullable(Some(&now()))),
                            )
                            .r#where(eq(s.data_source.id, spec.id))
                            .execute()?;
                    }
                } else {
                    let row = InsertDataSource::new(
                        spec.id,
                        spec.kind,
                        spec.name,
                        spec.credit,
                        spec.license,
                        spec.default_enabled,
                    )
                    .with_credit_url(nullable(spec.credit_url));
                    tx.insert(s.data_source).values([row]).execute()?;
                }
            }

            // Keep item counts accurate for local recipe sources on startup.
            let all_sources: Vec<SelectRecipeSource> = tx.select(()).from(s.recipe_source).all()?;
            let mut counts: HashMap<String, i64> = HashMap::new();
            for src in all_sources {
                *counts.entry(src.source_id).or_default() += 1;
            }
            for local_id in ["coach", "import", "owner"] {
                let count = counts.get(local_id).copied().unwrap_or(0);
                let ts = now();
                let mut update = UpdateDataSource::default().with_item_count(count);
                if local_id == "coach" && count > 0 {
                    update = update
                        .with_status("succeeded")
                        .with_last_success_at(set_nullable(Some(&ts)));
                }
                tx.update(s.data_source)
                    .set(update)
                    .r#where(eq(s.data_source.id, local_id))
                    .execute()?;
            }
            Ok(())
        })?;

        Ok(Self {
            db,
            images,
            fetcher,
            mealdb,
            myplate_dir,
            myplate_wayback,
            fdc,
            refresh_receipts: Arc::new(Mutex::new(HashMap::new())),
            running: Running::default(),
        })
    }

    /// Starts background initial loading for enabled autoloadable sources whose status is
    /// `"never"` or `"interrupted"`, unless `COACH_LIBRARY_AUTOLOAD=0` disables startup autoload.
    /// `myplate` is never autoloaded even if enabled; it runs only on explicit owner refresh.
    pub fn spawn_startup_autoload(&self) -> Result<Vec<String>, StorageError> {
        self.start_autoload(autoload_enabled())
    }

    pub fn start_autoload(&self, enabled: bool) -> Result<Vec<String>, StorageError> {
        if !enabled {
            return Ok(Vec::new());
        }
        let ts = now();
        let pending = self.db.write_sync(|tx, s| {
            let rows: Vec<SelectDataSource> = tx.select(()).from(s.data_source).all()?;
            let by_id: HashMap<String, SelectDataSource> =
                rows.into_iter().map(|r| (r.id.clone(), r)).collect();
            let mut to_run = Vec::new();
            for spec in SOURCES {
                if !spec.refreshable || !spec.autoload {
                    continue;
                }
                if let Some(row) = by_id.get(spec.id)
                    && row.enabled
                    && matches!(row.status.as_str(), "never" | "interrupted")
                {
                    tx.update(s.data_source)
                        .set(
                            UpdateDataSource::default()
                                .with_status("running")
                                .with_error(set_nullable(None::<&str>))
                                .with_started_at(set_nullable(Some(&ts)))
                                .with_finished_at(set_nullable(None::<&str>)),
                        )
                        .r#where(eq(s.data_source.id, spec.id))
                        .execute()?;
                    to_run.push(spec.id.to_owned());
                }
            }
            Ok(to_run)
        })?;

        if !pending.is_empty()
            && let Ok(claims) = self.running.claim(&pending)
        {
            self.run_in_background(claims);
        }
        Ok(pending)
    }

    fn run_in_background(&self, claims: Vec<Claim>) {
        let library = self.clone();
        tokio::spawn(async move {
            for claim in claims {
                let _ = library.run_source_now(&claim.source_id).await;
            }
        });
    }

    /// `row` as the owner sees it. A refresh that couldn't save its end left "running" behind.
    /// `running` was read before `row`, so one ending in between isn't taken for that.
    fn view(&self, mut row: SelectDataSource, running: &HashSet<String>) -> DataSourceView {
        if row.status == "running"
            && !running.contains(&row.id)
            && !self.running.now().contains(&row.id)
        {
            row.status = "interrupted".to_owned();
        }
        DataSourceView::from(row)
    }

    /// Runs a single source refresh inline and updates `data_source` status/progress.
    pub async fn run_source_now(&self, source_id: &str) -> Result<i64, String> {
        let start_ts = now();
        let sid = source_id.to_owned();
        self.db
            .write(move |tx, s| {
                tx.update(s.data_source)
                    .set(
                        UpdateDataSource::default()
                            .with_status("running")
                            .with_error(set_nullable(None::<&str>))
                            .with_started_at(set_nullable(Some(&start_ts)))
                            .with_finished_at(set_nullable(None::<&str>)),
                    )
                    .r#where(eq(s.data_source.id, &sid))
                    .execute()?;
                Ok(())
            })
            .await
            .map_err(|e| e.to_string())?;

        enum RunOutcome {
            Succeeded(i64),
            SucceededWithGaps { count: i64, warning: String },
            Paused(i64),
        }

        let result: Result<RunOutcome, String> = match source_id {
            "themealdb" => mealdb::sync_themealdb(
                self.db.clone(),
                self.images.clone(),
                self.fetcher.clone(),
                self.mealdb.clone(),
            )
            .await
            .map(|outcome| match outcome {
                mealdb::MealdbSyncOutcome::Succeeded(count) => RunOutcome::Succeeded(count),
                mealdb::MealdbSyncOutcome::SucceededWithGaps { count, warning } => {
                    RunOutcome::SucceededWithGaps { count, warning }
                }
                mealdb::MealdbSyncOutcome::Paused(count) => RunOutcome::Paused(count),
            }),
            "myplate" => match self.myplate_dir.as_deref() {
                Some(dir) => myplate::sync_myplate_from_dir(
                    self.db.clone(),
                    self.images.clone(),
                    self.fetcher.clone(),
                    dir,
                )
                .await
                .map(RunOutcome::Succeeded),
                None => myplate::sync_myplate_from_wayback(
                    self.db.clone(),
                    self.images.clone(),
                    self.fetcher.clone(),
                    self.myplate_wayback.clone(),
                )
                .await
                .map(|outcome| match outcome {
                    myplate::WaybackSyncOutcome::Succeeded(count) => RunOutcome::Succeeded(count),
                    myplate::WaybackSyncOutcome::Paused(count) => RunOutcome::Paused(count),
                }),
            },
            "fdcFoundation" | "fdcSrLegacy" => match coach_core::fdc::Dataset::parse(source_id) {
                Some(dataset) => fdc::sync_fdc(
                    self.db.clone(),
                    self.fetcher.clone(),
                    self.fdc.clone(),
                    dataset,
                )
                .await
                .map(|outcome| match outcome {
                    fdc::FdcSyncOutcome::Succeeded(count) => RunOutcome::Succeeded(count),
                    fdc::FdcSyncOutcome::Paused(count) => RunOutcome::Paused(count),
                }),
                None => Err(format!("Unknown FoodData Central source '{source_id}'.")),
            },
            other => Err(format!(
                "Loader for source '{other}' is not yet implemented."
            )),
        };

        let finish_ts = now();
        let sid = source_id.to_owned();
        match result {
            Ok(RunOutcome::Succeeded(count)) => {
                let _ = self
                    .db
                    .write(move |tx, s| {
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_status("succeeded")
                                    .with_phase(set_nullable(None::<&str>))
                                    .with_error(set_nullable(None::<&str>))
                                    .with_item_count(count)
                                    .with_finished_at(set_nullable(Some(&finish_ts)))
                                    .with_last_success_at(set_nullable(Some(&finish_ts))),
                            )
                            .r#where(eq(s.data_source.id, &sid))
                            .execute()?;
                        Ok(())
                    })
                    .await;
                Ok(count)
            }
            Ok(RunOutcome::SucceededWithGaps { count, warning }) => {
                let msg: String = warning.chars().take(500).collect();
                let _ = self
                    .db
                    .write(move |tx, s| {
                        let error_value = (!msg.is_empty()).then_some(msg.as_str());
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_status("succeeded")
                                    .with_phase(set_nullable(None::<&str>))
                                    .with_error(set_nullable(error_value))
                                    .with_item_count(count)
                                    .with_finished_at(set_nullable(Some(&finish_ts)))
                                    .with_last_success_at(set_nullable(Some(&finish_ts))),
                            )
                            .r#where(eq(s.data_source.id, &sid))
                            .execute()?;
                        Ok(())
                    })
                    .await;
                Ok(count)
            }
            Ok(RunOutcome::Paused(count)) => {
                let _ = self
                    .db
                    .write(move |tx, s| {
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_status("interrupted")
                                    .with_error(set_nullable(None::<&str>))
                                    .with_item_count(count)
                                    .with_finished_at(set_nullable(Some(&finish_ts))),
                            )
                            .r#where(eq(s.data_source.id, &sid))
                            .execute()?;
                        Ok(())
                    })
                    .await;
                Ok(count)
            }
            Err(message) => {
                let msg: String = message.chars().take(500).collect();
                let _ = self
                    .db
                    .write(move |tx, s| {
                        tx.update(s.data_source)
                            .set(
                                UpdateDataSource::default()
                                    .with_status("failed")
                                    .with_error(set_nullable(Some(&msg)))
                                    .with_finished_at(set_nullable(Some(&finish_ts))),
                            )
                            .r#where(eq(s.data_source.id, &sid))
                            .execute()?;
                        Ok(())
                    })
                    .await;
                Err(message)
            }
        }
    }
}

pub fn router(library: Library) -> Router {
    Router::new()
        .route("/", get(list_sources))
        .route("/refresh", post(refresh_sources))
        .route("/sources/{id}", patch(patch_source))
        .with_state(library)
}

fn unavailable(error: StorageError) -> Reply {
    eprintln!("Library storage unavailable: {error}");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        "Couldn't reach your library settings. Try again.".into(),
    )
}

fn invalid(message: impl Into<String>) -> Reply {
    (StatusCode::UNPROCESSABLE_ENTITY, message.into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSourceView {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub credit: String,
    pub credit_url: Option<String>,
    pub license: String,
    pub enabled: bool,
    pub status: String,
    pub phase: Option<String>,
    pub done: i64,
    pub total: Option<i64>,
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub last_success_at: Option<String>,
    pub item_count: i64,
    pub megabytes: Option<f64>,
    pub version: u32,
}

impl From<SelectDataSource> for DataSourceView {
    fn from(row: SelectDataSource) -> Self {
        Self {
            megabytes: find_spec(&row.id).and_then(|spec| spec.megabytes),
            id: row.id,
            kind: row.kind,
            name: row.name,
            credit: row.credit,
            credit_url: row.credit_url,
            license: row.license,
            enabled: row.enabled,
            status: row.status,
            phase: row.phase,
            done: row.done,
            total: row.total,
            error: row.error,
            started_at: row.started_at,
            finished_at: row.finished_at,
            last_success_at: row.last_success_at,
            item_count: row.item_count,
            version: row.version,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LibraryEnvelope {
    sources: Vec<DataSourceView>,
}

async fn list_sources(State(library): State<Library>) -> Result<Json<LibraryEnvelope>, Reply> {
    let running = library.running.now();
    let rows = library
        .db
        .read(|tx, s| {
            let sources: Vec<SelectDataSource> = tx
                .select(())
                .from(s.data_source)
                .order_by(asc(s.data_source.id))
                .all()?;
            Ok(sources)
        })
        .await
        .map_err(unavailable)?;

    let mut by_id: HashMap<String, SelectDataSource> =
        rows.into_iter().map(|r| (r.id.clone(), r)).collect();
    let mut ordered = Vec::with_capacity(SOURCES.len());
    for spec in SOURCES {
        if let Some(row) = by_id.remove(spec.id) {
            ordered.push(library.view(row, &running));
        }
    }
    Ok(Json(LibraryEnvelope { sources: ordered }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PatchSourceRequest {
    version: u32,
    enabled: bool,
}

async fn patch_source(
    State(library): State<Library>,
    Path(id): Path<String>,
    Json(input): Json<PatchSourceRequest>,
) -> Result<Json<DataSourceView>, Reply> {
    let Some(spec) = find_spec(&id) else {
        return Err((StatusCode::NOT_FOUND, "Unknown library source.".into()));
    };
    if spec.locked_enabled && !input.enabled {
        return Err(invalid(format!(
            "{} is a core library source and cannot be disabled.",
            spec.name
        )));
    }

    enum PatchOutcome {
        Updated(Box<SelectDataSource>),
        Stale,
        Missing,
    }

    let version = input.version;
    let enabled = input.enabled;
    let running = library.running.now();
    let outcome = library
        .db
        .write(move |tx, s| {
            let current: Option<SelectDataSource> = tx
                .select(())
                .from(s.data_source)
                .r#where(eq(s.data_source.id, &id))
                .get()?;
            let Some(current) = current else {
                return Ok(PatchOutcome::Missing);
            };
            if current.version == version + 1 && current.enabled == enabled {
                return Ok(PatchOutcome::Updated(Box::new(current)));
            }
            if current.version != version {
                return Ok(PatchOutcome::Stale);
            }
            let updated = tx
                .update(s.data_source)
                .set(
                    UpdateDataSource::default()
                        .with_enabled(enabled)
                        .with_version(version + 1),
                )
                .r#where(and(
                    eq(s.data_source.id, &id),
                    eq(s.data_source.version, version),
                ))
                .execute()?;
            if updated == 0 {
                return Ok(PatchOutcome::Stale);
            }
            let row: Option<SelectDataSource> = tx
                .select(())
                .from(s.data_source)
                .r#where(eq(s.data_source.id, &id))
                .get()?;
            Ok(row.map_or(PatchOutcome::Missing, |r| {
                PatchOutcome::Updated(Box::new(r))
            }))
        })
        .await
        .map_err(unavailable)?;

    match outcome {
        PatchOutcome::Updated(row) => Ok(Json(library.view(*row, &running))),
        PatchOutcome::Stale => Err((
            StatusCode::CONFLICT,
            "This source was updated elsewhere. Reload and try again.".into(),
        )),
        PatchOutcome::Missing => Err((StatusCode::NOT_FOUND, "Unknown library source.".into())),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RefreshRequest {
    request_id: String,
    #[serde(default)]
    sources: Option<Vec<String>>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshResponse {
    started: Vec<String>,
    running: Vec<String>,
}

async fn refresh_sources(
    State(library): State<Library>,
    Json(input): Json<RefreshRequest>,
) -> Result<Response, Reply> {
    if !valid_request_id(&input.request_id) {
        return Err(invalid("Reload and try again."));
    }
    let body = serde_json::json!({ "sources": input.sources }).to_string();

    if let Some(receipt) = library
        .refresh_receipts
        .lock()
        .unwrap()
        .get(&input.request_id)
        .cloned()
    {
        return if receipt.body == body {
            Ok(Json(receipt.response).into_response())
        } else {
            Err((
                StatusCode::CONFLICT,
                "This refresh request was already sent with different sources.".into(),
            ))
        };
    }

    let current_rows = library
        .db
        .read(|tx, s| {
            let rows: Vec<SelectDataSource> = tx.select(()).from(s.data_source).all()?;
            Ok(rows)
        })
        .await
        .map_err(unavailable)?;
    let row_map: HashMap<String, SelectDataSource> = current_rows
        .into_iter()
        .map(|r| (r.id.clone(), r))
        .collect();

    let requested: Vec<String> = match input.sources {
        Some(list) => {
            if list.is_empty() {
                return Err(invalid("Select at least one library source to refresh."));
            }
            let mut seen = HashSet::new();
            let mut deduped = Vec::new();
            for id in list {
                let Some(spec) = find_spec(&id) else {
                    return Err(invalid(format!("Unknown library source: {id}")));
                };
                if !spec.refreshable {
                    return Err(invalid(format!(
                        "{} cannot be refreshed manually.",
                        spec.name
                    )));
                }
                let Some(row) = row_map.get(&id) else {
                    return Err(invalid(format!("Unknown library source: {id}")));
                };
                if !row.enabled {
                    return Err(invalid(format!("{} is disabled.", spec.name)));
                }
                if seen.insert(id.clone()) {
                    deduped.push(id);
                }
            }
            deduped
        }
        None => SOURCES
            .iter()
            .filter(|spec| spec.refreshable)
            .filter(|spec| row_map.get(spec.id).is_some_and(|r| r.enabled))
            .map(|spec| spec.id.to_owned())
            .collect(),
    };

    let claims = library.running.claim(&requested).map_err(|running| {
        (
            StatusCode::CONFLICT,
            format!("Already refreshing: {}.", running.join(", ")),
        )
    })?;

    let ts = now();
    let to_mark = requested.clone();
    library
        .db
        .write(move |tx, s| {
            for id in &to_mark {
                tx.update(s.data_source)
                    .set(
                        UpdateDataSource::default()
                            .with_status("running")
                            .with_error(set_nullable(None::<&str>))
                            .with_started_at(set_nullable(Some(&ts)))
                            .with_finished_at(set_nullable(None::<&str>)),
                    )
                    .r#where(eq(s.data_source.id, id))
                    .execute()?;
            }
            Ok(())
        })
        .await
        .map_err(unavailable)?;

    let response = RefreshResponse {
        started: requested,
        running: Vec::new(),
    };
    library.refresh_receipts.lock().unwrap().insert(
        input.request_id,
        RefreshReceipt {
            body,
            response: response.clone(),
        },
    );

    library.run_in_background(claims);

    Ok((StatusCode::ACCEPTED, Json(response)).into_response())
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    use futures_util::future::BoxFuture;
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        foods::tests::temp_db,
        recipes::{
            fetch::{FetchError, Page},
            store::{ListFilter, hydrate_recipe, list_dishes, list_recipe_summaries},
        },
    };

    const JPEG: &[u8] = b"\xFF\xD8\xFF\xE0 fake jpeg";

    #[derive(Clone)]
    enum FakeOutcome {
        Ok(String, Vec<u8>),
        Status(u16),
        Unreachable(String),
        Delay(Duration, Box<FakeOutcome>),
        Gate(
            Arc<tokio::sync::Notify>,
            Arc<tokio::sync::Notify>,
            Box<FakeOutcome>,
        ),
    }

    type FakePages = Arc<Mutex<HashMap<String, FakeOutcome>>>;
    type FakeSequences = Arc<Mutex<HashMap<String, VecDeque<FakeOutcome>>>>;
    type UrlCalls = Arc<Mutex<HashMap<String, usize>>>;

    #[derive(Clone, Default)]
    struct FakeFetcher {
        pages: FakePages,
        sequences: FakeSequences,
        calls: Arc<AtomicUsize>,
        url_calls: UrlCalls,
    }

    impl FakeFetcher {
        fn json(&self, url: &str, body: &Value) {
            self.pages.lock().unwrap().insert(
                url.to_owned(),
                FakeOutcome::Ok("application/json".to_owned(), body.to_string().into_bytes()),
            );
        }

        fn html(&self, url: &str, body: &str) {
            self.pages.lock().unwrap().insert(
                url.to_owned(),
                FakeOutcome::Ok(
                    "text/html; charset=utf-8".to_owned(),
                    body.as_bytes().to_vec(),
                ),
            );
        }

        fn bytes(&self, url: &str, content_type: &str, data: &[u8]) {
            self.pages.lock().unwrap().insert(
                url.to_owned(),
                FakeOutcome::Ok(content_type.to_owned(), data.to_vec()),
            );
        }

        fn status(&self, url: &str, code: u16) {
            self.pages
                .lock()
                .unwrap()
                .insert(url.to_owned(), FakeOutcome::Status(code));
        }

        fn unreachable(&self, url: &str, detail: &str) {
            self.pages
                .lock()
                .unwrap()
                .insert(url.to_owned(), FakeOutcome::Unreachable(detail.to_owned()));
        }

        fn sequence(&self, url: &str, outcomes: Vec<FakeOutcome>) {
            self.sequences
                .lock()
                .unwrap()
                .insert(url.to_owned(), VecDeque::from(outcomes));
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn calls_for(&self, url: &str) -> usize {
            self.url_calls
                .lock()
                .unwrap()
                .get(url)
                .copied()
                .unwrap_or(0)
        }
    }

    impl PageFetcher for FakeFetcher {
        fn get(&self, url: String, _max: u64) -> BoxFuture<'static, Result<Page, FetchError>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            *self
                .url_calls
                .lock()
                .unwrap()
                .entry(url.clone())
                .or_default() += 1;
            let seq_hit = self
                .sequences
                .lock()
                .unwrap()
                .get_mut(&url)
                .and_then(VecDeque::pop_front);
            let hit = seq_hit.or_else(|| self.pages.lock().unwrap().get(&url).cloned());
            Box::pin(async move {
                let mut current = hit;
                loop {
                    match current {
                        Some(FakeOutcome::Delay(dur, next)) => {
                            tokio::time::sleep(dur).await;
                            current = Some(*next);
                        }
                        Some(FakeOutcome::Gate(entered, release, next)) => {
                            entered.notify_one();
                            release.notified().await;
                            current = Some(*next);
                        }
                        Some(FakeOutcome::Ok(ct, body)) => {
                            return Ok(Page {
                                url,
                                content_type: Some(ct),
                                body,
                            });
                        }
                        Some(FakeOutcome::Status(code)) => return Err(FetchError::Status(code)),
                        Some(FakeOutcome::Unreachable(detail)) => {
                            return Err(FetchError::Unreachable(detail));
                        }
                        None => {
                            return Ok(Page {
                                url,
                                content_type: Some("application/json".to_owned()),
                                body: br#"{"meals":null}"#.to_vec(),
                            });
                        }
                    }
                }
            })
        }
    }

    fn fast_mealdb_config(key: &str) -> mealdb::MealdbSyncConfig {
        mealdb::MealdbSyncConfig {
            key: key.to_owned(),
            request_delay: Duration::ZERO,
            backoff_base: Duration::ZERO,
            backoff_max: Duration::ZERO,
            max_retries: 3,
            max_consecutive_failures: 5,
            fetch_timeout: Duration::from_secs(5),
        }
    }

    fn fast_wayback_config(max_items: Option<usize>) -> myplate::WaybackSyncConfig {
        myplate::WaybackSyncConfig {
            max_items,
            request_delay: Duration::ZERO,
            backoff_base: Duration::ZERO,
            backoff_max: Duration::ZERO,
            max_retries: 3,
            max_consecutive_transient_failures: 3,
            cdx_timeout: Duration::from_secs(5),
            fetch_timeout: Duration::from_secs(5),
        }
    }

    /// Far longer than any refresh here takes, even on a busy machine.
    const STUCK: Duration = Duration::from_secs(60);

    type Sync = tokio::task::JoinHandle<Result<i64, String>>;

    /// Waits until `sync` makes the request behind `entered`. It fails at once when `sync`
    /// ends first, for example because the disk is full: nothing would ever wake this.
    async fn reached(entered: &tokio::sync::Notify, sync: &mut Sync) {
        tokio::select! {
            biased;
            () = entered.notified() => {}
            ended = sync => panic!("the sync ended before the request to wait for: {ended:?}"),
            () = tokio::time::sleep(STUCK) => panic!("the sync is stuck before the request"),
        }
    }

    async fn finished(sync: Sync) -> i64 {
        tokio::time::timeout(STUCK, sync)
            .await
            .expect("the sync is stuck")
            .unwrap()
            .unwrap()
    }

    /// The source once it isn't running any more.
    async fn ended(lib: &Library, id: &str) -> DataSourceView {
        let deadline = std::time::Instant::now() + STUCK;
        loop {
            let Json(list) = list_sources(State(lib.clone())).await.unwrap();
            let source = list.sources.into_iter().find(|s| s.id == id).unwrap();
            if source.status != "running" {
                return source;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "{id} is still running"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    struct Env {
        db: CoachDb,
        db_path: PathBuf,
        images: PathBuf,
        fake: FakeFetcher,
    }

    impl Env {
        fn library(&self) -> Library {
            self.library_with("1", None, fast_wayback_config(None))
        }

        fn library_with(
            &self,
            mealdb_key: &str,
            myplate_dir: Option<PathBuf>,
            wayback: myplate::WaybackSyncConfig,
        ) -> Library {
            self.library_with_configs(fast_mealdb_config(mealdb_key), myplate_dir, wayback)
        }

        fn library_with_mealdb(&self, mealdb: mealdb::MealdbSyncConfig) -> Library {
            self.library_with_configs(mealdb, None, fast_wayback_config(None))
        }

        fn library_with_configs(
            &self,
            mealdb: mealdb::MealdbSyncConfig,
            myplate_dir: Option<PathBuf>,
            wayback: myplate::WaybackSyncConfig,
        ) -> Library {
            self.library_with_loaders(LoaderConfig {
                mealdb,
                myplate_dir,
                myplate_wayback: wayback,
                fdc: self.fdc_config(),
            })
        }

        fn library_with_loaders(&self, config: LoaderConfig) -> Library {
            Library::with_config(
                self.db.clone(),
                self.images.clone(),
                Arc::new(self.fake.clone()),
                config,
            )
            .unwrap()
        }

        fn fdc_config(&self) -> fdc::FdcConfig {
            fdc::FdcConfig::new(self.images.join("downloads"))
        }
    }

    impl Drop for Env {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.db_path);
            let _ = std::fs::remove_dir_all(&self.images);
        }
    }

    fn setup(name: &str) -> Env {
        let (db, db_path) = temp_db(name);
        let images = std::env::temp_dir().join(format!(
            "coach-lib-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        Env {
            db,
            db_path,
            images,
            fake: FakeFetcher::default(),
        }
    }

    #[tokio::test]
    async fn sources_seed_idempotently_and_stale_running_becomes_interrupted() {
        let env = setup("lib-seed");
        let lib = env.library();

        let Json(list) = list_sources(State(lib.clone())).await.unwrap();
        assert_eq!(list.sources.len(), SOURCES.len());
        let myplate = list.sources.iter().find(|s| s.id == "myplate").unwrap();
        assert!(!myplate.enabled, "myplate must start disabled by default");
        let mealdb = list.sources.iter().find(|s| s.id == "themealdb").unwrap();
        assert!(mealdb.enabled);

        // Simulate a crash leaving themealdb in 'running', then restart Library.
        env.db
            .write(|tx, s| {
                tx.update(s.data_source)
                    .set(UpdateDataSource::default().with_status("running"))
                    .r#where(eq(s.data_source.id, "themealdb"))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();

        let lib2 = env.library();
        let Json(list2) = list_sources(State(lib2)).await.unwrap();
        let mealdb2 = list2.sources.iter().find(|s| s.id == "themealdb").unwrap();
        assert_eq!(mealdb2.status, "interrupted");
    }

    #[tokio::test]
    async fn patch_source_toggles_enabled_validates_version_and_protects_core_sources() {
        let env = setup("lib-patch");
        let lib = env.library();

        // Core sources cannot be disabled.
        let err = patch_source(
            State(lib.clone()),
            Path("coach".into()),
            Json(PatchSourceRequest {
                version: 1,
                enabled: false,
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(err.0, StatusCode::UNPROCESSABLE_ENTITY);

        // Toggle myplate on, retry same version succeeds idempotently, stale fails with 409.
        let Json(on) = patch_source(
            State(lib.clone()),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: 1,
                enabled: true,
            }),
        )
        .await
        .unwrap();
        assert!(on.enabled);
        assert_eq!(on.version, 2);

        let Json(retry) = patch_source(
            State(lib.clone()),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: 1,
                enabled: true,
            }),
        )
        .await
        .unwrap();
        assert_eq!(retry.version, 2);

        let stale = patch_source(
            State(lib),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: 1,
                enabled: false,
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(stale.0, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn themealdb_loader_ingests_dedupes_maps_dominica_vs_dominican_and_caches_images() {
        let env = setup("lib-mealdb");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=c",
            &json!({
                "meals": [
                    {
                        "idMeal": "90001",
                        "strMeal": "Callaloo Greens Stew",
                        "strCategory": "Side",
                        "strCountry": "Dominica",
                        "strInstructions": "step 1\r\nRinse the greens and chop finely.\r\n\r\nstep 2\r\nSimmer with coconut milk and garlic for 15 minutes.",
                        "strMealThumb": "https://img.example/callaloo.jpg",
                        "strTags": "Greens, Stew, greens",
                        "strYoutube": "https://youtube.example/watch?v=abc",
                        "strIngredient1": "Dasheen Leaves",
                        "strMeasure1": "1 lb",
                        "strIngredient2": "Coconut Milk",
                        "strMeasure2": "1 cup",
                        "strIngredient3": "Garlic",
                        "strMeasure3": "2 cloves",
                        "strIngredient4": "",
                        "strMeasure4": ""
                    }
                ]
            }),
        );
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=m",
            &json!({
                "meals": [
                    {
                        "idMeal": "90002",
                        "strMeal": "Mangu Plantain Mash",
                        "strCategory": "Breakfast",
                        "strCountry": "Dominican Republic",
                        "strInstructions": "1. Boil peeled green plantains until tender.\n2. Mash with olive oil and cold water.",
                        "strMealThumb": "https://img.example/mangu.jpg",
                        "strTags": "Breakfast",
                        "strYoutube": "",
                        "strIngredient1": "Green Plantains",
                        "strMeasure1": "4",
                        "strIngredient2": "Olive Oil",
                        "strMeasure2": "2 tblsp"
                    }
                ]
            }),
        );
        env.fake.bytes(
            "https://img.example/callaloo.jpg/medium",
            "image/jpeg",
            JPEG,
        );
        env.fake
            .bytes("https://img.example/mangu.jpg/medium", "image/jpeg", JPEG);

        let lib = env.library();

        let count = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(count, 2);
        // 36 letter/digit queries + 2 image downloads = 38 calls
        assert_eq!(env.fake.calls(), 38);

        let summaries = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert_eq!(summaries.len(), 2);

        let callaloo = summaries
            .iter()
            .find(|r| r.name == "Callaloo Greens Stew")
            .unwrap();
        assert_eq!(callaloo.cuisine.as_deref(), Some("caribbean"));
        assert_eq!(callaloo.area.as_deref(), Some("Dominica"));
        assert_eq!(callaloo.course.as_deref(), Some("side"));
        assert_eq!(callaloo.servings, None, "servings must never be invented");
        assert!(callaloo.image_url.is_some());

        let mangu = summaries
            .iter()
            .find(|r| r.name == "Mangu Plantain Mash")
            .unwrap();
        assert_eq!(mangu.cuisine.as_deref(), Some("dominican"));
        assert_eq!(mangu.area.as_deref(), Some("Dominican Republic"));
        assert_eq!(mangu.course.as_deref(), Some("breakfast"));

        // Verify standalone "step 1" / "step 2" markers were stripped cleanly.
        let callaloo_id = callaloo.id.clone();
        let detail = env
            .db
            .read(move |tx, s| hydrate_recipe(tx, s, &callaloo_id, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(detail.steps.len(), 2);
        assert_eq!(detail.steps[0].text, "Rinse the greens and chop finely.");
        assert_eq!(detail.tags, vec!["Greens", "Stew"]);

        // Re-running TheMealDB sync is completely idempotent: zero duplicate recipes or dishes,
        // and already-cached images are skipped (only 36 letter queries).
        let before_calls = env.fake.calls();
        let count_again = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(count_again, 2);
        assert_eq!(env.fake.calls() - before_calls, 36);

        let dishes = env
            .db
            .read(|tx, s| list_dishes(tx, s, None, None, None, false))
            .await
            .unwrap();
        assert_eq!(dishes.len(), 2);
    }

    #[tokio::test]
    async fn myplate_original_html_parser_handles_real_drupal_quirks_and_ingests_cleanly() {
        let env = setup("lib-myplate");
        let sample_html = r#"<!doctype html>
<html>
<head>
  <script type="application/ld+json">
  {
    "@context": "https://schema.org",
    "@graph": [{
      "@type": "Recipe",
      "@id": "https://www.myplate.gov/recipes/baked-oat-bars",
      "name": "Baked Oat Bars",
      "description": "Simple baked oat bars for snacks.",
      "recipeYield": "12",
      "prepTime": "PT15S",
      "cookTime": "PT25S",
      "totalTime": "PT40S",
      "nutrition": { "@type": "NutritionInformation", "calories": "160.2" }
    }]
  }
  </script>
</head>
<body>
  <div class="mp-recipe-full__detail--yield">
    <span class="mp-recipe-full__detail--label">Makes:</span>
    <span class="mp-recipe-full__detail--data">12 Bars</span>
  </div>
  <div class="mp-recipe-full__detail--prep-time">
    <span class="mp-recipe-full__detail--data">15 minutes</span>
  </div>
  <div class="mp-recipe-full__detail--cook-time">
    <span class="mp-recipe-full__detail--data">25 minutes</span>
  </div>
  <div class="field--name-field-ingredients">
    <b>Dry mix</b>
    <ul>
      <li class="field__item">2 cups rolled oats</li>
      <li class="field__item">1 tsp cinnamon</li>
    </ul>
    <b>Wet mix</b>
    <ul>
      <li class="field__item">1 cup unsweetened applesauce</li>
    </ul>
  </div>
  <div class="field--name-field-instructions">
    <div class="field__item">
      <ol>
        <li>1. Stir dry and wet ingredients in a mixing bowl.</li>
        <li>2. Press into a pan and bake at 350 F for 25 minutes.</li>
      </ol>
    </div>
  </div>
  <div class="field--name-field-recipe-serving-size">Serving Size: 1 bar</div>
  <form class="mp-recipe-full__nutrition-form">
    <table>
      <tr class="np_row"><td>Total Calories</td><td>160</td></tr>
      <tr class="np_row"><td>Total Fat</td><td>3 g</td></tr>
      <tr class="np_row"><td>Saturated Fat</td><td>0.5 g</td></tr>
      <tr class="np_row"><td>Sodium</td><td>45 mg</td></tr>
      <tr class="np_row"><td>Carbohydrates</td><td>29 g</td></tr>
      <tr class="np_row"><td>Dietary Fiber</td><td>4 g</td></tr>
      <tr class="np_row"><td>Total Sugars</td><td>8 g</td></tr>
      <tr class="np_row"><td>Protein</td><td>5 g</td></tr>
    </table>
  </form>
</body>
</html>"#;

        // Also include a second archived recipe with NO prep/cook time to ensure None (never 0).
        let no_time_html = r#"<!doctype html>
<html>
<body>
  <h1 class="mp-recipe-full__title">Citrus Chicken Rice Bowl</h1>
  <div class="mp-recipe-full__detail--yield">
    <span class="mp-recipe-full__detail--data">4 Servings</span>
  </div>
  <div class="field--name-field-ingredients">
    <ul><li>1 lb chicken breast, diced</li><li>2 cups brown rice</li></ul>
  </div>
  <div class="field--name-field-instructions">
    <div class="field__item"><p>Cook chicken and serve over warm brown rice.</p></div>
  </div>
</body>
</html>"#;

        // Third file pretending to come from myplate.food must be rejected cleanly.
        let non_gov_html = r#"<html><head><script type="application/ld+json">
        {"@type":"Recipe","@id":"https://myplate.food/recipes/forbidden","name":"Nope"}
        </script></head><body><div class="field--name-field-ingredients"><ul><li>1 cup water</li></ul></div></body></html>"#;

        let archive_dir = env.images.join("myplate-archive");
        tokio::fs::create_dir_all(&archive_dir).await.unwrap();
        tokio::fs::write(archive_dir.join("baked-oat-bars.html"), sample_html)
            .await
            .unwrap();
        tokio::fs::write(
            archive_dir.join("citrus-chicken-rice-bowl.html"),
            no_time_html,
        )
        .await
        .unwrap();
        tokio::fs::write(archive_dir.join("forbidden.html"), non_gov_html)
            .await
            .unwrap();

        let lib = env.library_with("1", Some(archive_dir), fast_wayback_config(None));

        let count = lib.run_source_now("myplate").await.unwrap();
        assert_eq!(count, 2, "only original myplate.gov pages should ingest");

        let summaries = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert_eq!(summaries.len(), 2);

        let bars_summary = summaries
            .iter()
            .find(|r| r.name == "Baked Oat Bars")
            .unwrap();
        let bars_id = bars_summary.id.clone();
        let bars = env
            .db
            .read(move |tx, s| hydrate_recipe(tx, s, &bars_id, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(bars.servings, Some(12));
        assert_eq!(bars.yield_text.as_deref(), Some("12 Bars"));
        assert_eq!(bars.prep_minutes, Some(15));
        assert_eq!(bars.cook_minutes, Some(25));
        assert_eq!(bars.total_minutes, Some(40));
        assert_eq!(bars.ingredients.len(), 3);
        assert_eq!(bars.steps.len(), 2);
        assert_eq!(
            bars.steps[0].text,
            "Stir dry and wet ingredients in a mixing bowl."
        );
        let declared = bars.declared_nutrition.unwrap();
        assert_eq!(
            declared.basis,
            coach_core::recipe::DeclaredNutritionBasis::MyPlate
        );
        assert_eq!(declared.serving_size.as_deref(), Some("1 bar"));
        assert_eq!(declared.per_serving.kcal, Some(160.0));
        assert_eq!(declared.per_serving.protein_g, Some(5.0));
        assert_eq!(declared.per_serving.fiber_g, Some(4.0));
        assert_eq!(declared.per_serving.sodium_mg, Some(45.0));

        let bowl_summary = summaries
            .iter()
            .find(|r| r.name == "Citrus Chicken Rice Bowl")
            .unwrap();
        assert_eq!(bowl_summary.total_minutes, None);
        assert_eq!(bowl_summary.servings, Some(4));

        // Re-running is idempotent.
        let count_again = lib.run_source_now("myplate").await.unwrap();
        assert_eq!(count_again, 2);
    }

    #[tokio::test]
    async fn themealdb_offline_failure_sets_failed_status_and_keeps_existing_recipes() {
        let env = setup("lib-mealdb-offline");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=a",
            &json!({
                "meals": [{
                    "idMeal": "91001",
                    "strMeal": "Adobo Roast Chicken",
                    "strCategory": "Chicken",
                    "strCountry": "United States",
                    "strInstructions": "Season chicken and roast until cooked through.",
                    "strMealThumb": "",
                    "strTags": "",
                    "strYoutube": "",
                    "strIngredient1": "Chicken Thighs",
                    "strMeasure1": "2 lb"
                }]
            }),
        );

        let lib = env.library();

        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);

        // Simulate a complete offline outage on the next refresh: circuit breaker stops after
        // 5 consecutive letter failures instead of grinding through all 36 letters.
        let calls_before_offline = env.fake.calls();
        for ch in ('a'..='z').chain('0'..='9') {
            env.fake.unreachable(
                &format!("https://www.themealdb.com/api/json/v1/1/search.php?f={ch}"),
                "dns failed",
            );
        }
        let err = lib.run_source_now("themealdb").await.unwrap_err();
        assert!(err.contains("TheMealDB"), "unexpected error: {err}");
        assert!(
            err.contains("5 consecutive"),
            "expected consecutive-failure circuit breaker message, got: {err}"
        );
        // 5 letters * (1 initial + 3 retries) = 20 attempts, NOT 36 * 4 = 144.
        assert_eq!(env.fake.calls() - calls_before_offline, 20);

        let Json(list) = list_sources(State(lib)).await.unwrap();
        let mealdb = list.sources.iter().find(|s| s.id == "themealdb").unwrap();
        assert_eq!(mealdb.status, "failed");
        assert!(mealdb.error.as_deref().is_some_and(|e| !e.is_empty()));
        assert!(
            mealdb.last_success_at.is_some(),
            "earlier last_success_at must be preserved"
        );

        // Earlier synced recipes stay intact.
        let summaries = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "Adobo Roast Chicken");
    }

    #[tokio::test]
    async fn themealdb_retries_transient_timeouts_and_5xx_with_backoff() {
        let env = setup("lib-mealdb-backoff");
        let h_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=h";
        let h_body = json!({
            "meals": [{
                "idMeal": "96001",
                "strMeal": "Herb Roasted Halibut",
                "strCategory": "Seafood",
                "strCountry": "United States",
                "strInstructions": "Roast halibut with herbs and lemon.",
                "strMealThumb": "",
                "strTags": "Seafood",
                "strYoutube": "",
                "strIngredient1": "Halibut",
                "strMeasure1": "1 lb"
            }]
        })
        .to_string()
        .into_bytes();

        // Attempt 1 times out (> 40ms), attempt 2 returns HTTP 503, attempt 3 succeeds.
        env.fake.sequence(
            h_url,
            vec![
                FakeOutcome::Delay(
                    Duration::from_millis(120),
                    Box::new(FakeOutcome::Ok("application/json".into(), h_body.clone())),
                ),
                FakeOutcome::Status(503),
                FakeOutcome::Ok("application/json".into(), h_body),
            ],
        );

        let mut cfg = fast_mealdb_config("1");
        cfg.backoff_base = Duration::from_millis(1);
        cfg.backoff_max = Duration::from_millis(8);
        cfg.fetch_timeout = Duration::from_millis(40);
        cfg.max_retries = 3;

        let lib = env.library_with_mealdb(cfg);
        let count = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            env.fake.calls_for(h_url),
            3,
            "letter 'h' should retry timeout and 503 then succeed"
        );

        let Json(list) = list_sources(State(lib)).await.unwrap();
        let mealdb = list.sources.iter().find(|s| s.id == "themealdb").unwrap();
        assert_eq!(mealdb.status, "succeeded");
        assert_eq!(mealdb.error, None);
        assert_eq!(mealdb.done, 36);
        assert_eq!(mealdb.total, Some(36));
    }

    #[tokio::test]
    async fn themealdb_skips_exhausted_letter_finishes_with_gaps_and_next_refresh_retries_only_missing()
     {
        let env = setup("lib-mealdb-gaps");
        let a_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=a";
        let h_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=h";
        let t_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=t";

        env.fake.json(
            a_url,
            &json!({
                "meals": [{
                    "idMeal": "97001",
                    "strMeal": "Arroz con Pollo",
                    "strCategory": "Chicken",
                    "strCountry": "Dominican Republic",
                    "strInstructions": "Simmer chicken and rice with sofrito.",
                    "strMealThumb": "https://img.example/arroz.jpg",
                    "strTags": "Rice",
                    "strYoutube": "",
                    "strIngredient1": "Chicken",
                    "strMeasure1": "1 lb"
                }]
            }),
        );
        env.fake.json(
            t_url,
            &json!({
                "meals": [{
                    "idMeal": "97002",
                    "strMeal": "Tostones",
                    "strCategory": "Side",
                    "strCountry": "Dominican Republic",
                    "strInstructions": "Fry, smash, and fry green plantains.",
                    "strMealThumb": "https://img.example/tostones.jpg",
                    "strTags": "Plantain",
                    "strYoutube": "",
                    "strIngredient1": "Green Plantains",
                    "strMeasure1": "2"
                }]
            }),
        );
        env.fake
            .bytes("https://img.example/arroz.jpg/medium", "image/jpeg", JPEG);
        env.fake.bytes(
            "https://img.example/tostones.jpg/medium",
            "image/jpeg",
            JPEG,
        );

        // Run 1: letter 'h' exhausts retries (persistent 503), while all other 35 letters succeed.
        env.fake.status(h_url, 503);

        let mut cfg = fast_mealdb_config("1");
        cfg.max_retries = 2;
        let lib = env.library_with_mealdb(cfg);

        let count1 = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(
            count1, 2,
            "recipes from all other letters must still ingest"
        );
        assert_eq!(
            env.fake.calls_for(h_url),
            3,
            "'h' should attempt 1 initial + 2 retries"
        );
        assert_eq!(env.fake.calls_for(a_url), 1);
        assert_eq!(env.fake.calls_for(t_url), 1);

        let Json(list1) = list_sources(State(lib.clone())).await.unwrap();
        let m1 = list1.sources.iter().find(|s| s.id == "themealdb").unwrap();
        assert_eq!(m1.status, "succeeded");
        assert_eq!(m1.phase, None);
        assert_eq!(m1.done, 35);
        assert_eq!(m1.total, Some(36));
        assert_eq!(m1.item_count, 2);
        assert!(m1.last_success_at.is_some());
        let warning = m1.error.as_deref().unwrap_or("");
        assert!(
            warning.contains("35/36") && warning.contains("'h'"),
            "expected gap warning naming 'h', got: {warning}"
        );

        // Run 2: 'h' recovers. Refresh must query ONLY 'h' (1 search call) + its new image (1 call),
        // without re-fetching any of the 35 already-completed letters!
        env.fake.json(
            h_url,
            &json!({
                "meals": [{
                    "idMeal": "97003",
                    "strMeal": "Habichuelas Guisadas",
                    "strCategory": "Side",
                    "strCountry": "Dominican Republic",
                    "strInstructions": "Simmer red beans with pumpkin and cilantro.",
                    "strMealThumb": "https://img.example/habichuelas.jpg",
                    "strTags": "Beans",
                    "strYoutube": "",
                    "strIngredient1": "Red Beans",
                    "strMeasure1": "2 cups"
                }]
            }),
        );
        env.fake.bytes(
            "https://img.example/habichuelas.jpg/medium",
            "image/jpeg",
            JPEG,
        );

        let calls_before_run2 = env.fake.calls();
        let count2 = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(count2, 3);
        assert_eq!(
            env.fake.calls() - calls_before_run2,
            2,
            "second refresh must fetch only missing letter 'h' plus its 1 image"
        );
        assert_eq!(env.fake.calls_for(a_url), 1, "'a' must not be re-fetched");
        assert_eq!(env.fake.calls_for(t_url), 1, "'t' must not be re-fetched");
        assert_eq!(env.fake.calls_for(h_url), 4);

        let Json(list2) = list_sources(State(lib.clone())).await.unwrap();
        let m2 = list2.sources.iter().find(|s| s.id == "themealdb").unwrap();
        assert_eq!(m2.status, "succeeded");
        assert_eq!(
            m2.error, None,
            "gap warning must clear once all 36 complete"
        );
        assert_eq!(m2.done, 36);
        assert_eq!(m2.total, Some(36));
        assert_eq!(m2.item_count, 3);

        // Run 3: once all 36 letters have succeeded, the next manual refresh starts a fresh
        // 36-letter cycle to pick up upstream updates (with 0 redundant image downloads).
        let calls_before_run3 = env.fake.calls();
        let count3 = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(count3, 3);
        assert_eq!(env.fake.calls() - calls_before_run3, 36);
    }

    #[tokio::test]
    async fn themealdb_pauses_when_disabled_mid_run_and_resumes_remaining_letters() {
        let env = setup("lib-mealdb-pause");
        let lib = env.library();

        let a_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=a";
        let b_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=b";
        let c_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=c";

        env.fake.json(
            a_url,
            &json!({
                "meals": [{
                    "idMeal": "98001",
                    "strMeal": "Apple Crisp",
                    "strCategory": "Dessert",
                    "strCountry": "United States",
                    "strInstructions": "Bake apples with oat topping.",
                    "strMealThumb": "",
                    "strTags": "",
                    "strYoutube": "",
                    "strIngredient1": "Apples",
                    "strMeasure1": "4"
                }]
            }),
        );
        let b_entered = Arc::new(tokio::sync::Notify::new());
        let b_release = Arc::new(tokio::sync::Notify::new());
        env.fake.sequence(
            b_url,
            vec![FakeOutcome::Gate(
                b_entered.clone(),
                b_release.clone(),
                Box::new(FakeOutcome::Ok(
                    "application/json".into(),
                    br#"{"meals":null}"#.to_vec(),
                )),
            )],
        );

        let runner = lib.clone();
        let mut handle = tokio::spawn(async move { runner.run_source_now("themealdb").await });
        reached(&b_entered, &mut handle).await;
        let Json(disabled) = patch_source(
            State(lib.clone()),
            Path("themealdb".into()),
            Json(PatchSourceRequest {
                version: 1,
                enabled: false,
            }),
        )
        .await
        .unwrap();
        assert!(!disabled.enabled);
        b_release.notify_one();

        let paused_count = finished(handle).await;
        assert_eq!(paused_count, 1);
        assert_eq!(env.fake.calls_for(a_url), 1);
        assert_eq!(env.fake.calls_for(b_url), 1);
        assert_eq!(
            env.fake.calls_for(c_url),
            0,
            "sync must stop before fetching 'c' once disabled"
        );

        let Json(paused_list) = list_sources(State(lib.clone())).await.unwrap();
        let m = paused_list
            .sources
            .iter()
            .find(|s| s.id == "themealdb")
            .unwrap();
        assert_eq!(m.status, "interrupted");
        assert_eq!(m.done, 2);
        assert_eq!(m.total, Some(36));

        // Re-enable and resume: fetches only the remaining 34 letters ('c'..='z', '0'..='9').
        let _ = patch_source(
            State(lib.clone()),
            Path("themealdb".into()),
            Json(PatchSourceRequest {
                version: m.version,
                enabled: true,
            }),
        )
        .await
        .unwrap();
        let calls_before_resume = env.fake.calls();
        let final_count = lib.run_source_now("themealdb").await.unwrap();
        assert_eq!(final_count, 1);
        assert_eq!(env.fake.calls() - calls_before_resume, 34);
        assert_eq!(env.fake.calls_for(a_url), 1);
        assert_eq!(env.fake.calls_for(b_url), 1);
        assert_eq!(env.fake.calls_for(c_url), 1);
    }

    #[tokio::test]
    async fn themealdb_refresh_preserves_owner_soft_delete_and_updates_upstream_content_in_place() {
        let env = setup("lib-mealdb-refresh-owner-state");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=s",
            &json!({
                "meals": [{
                    "idMeal": "92001",
                    "strMeal": "Spiced Chickpea Stew",
                    "strCategory": "Vegetarian",
                    "strCountry": "Morocco",
                    "strInstructions": "Simmer chickpeas with cumin for 20 minutes.",
                    "strMealThumb": "",
                    "strTags": "Stew",
                    "strYoutube": "",
                    "strIngredient1": "Chickpeas",
                    "strMeasure1": "2 cups"
                }]
            }),
        );

        let lib = env.library();

        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);
        let summaries = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        let recipe_id = summaries[0].id.clone();

        // Owner sets servings and soft-deletes the recipe.
        let id_for_update = recipe_id.clone();
        let deleted_ts = now();
        let ts_clone = deleted_ts.clone();
        env.db
            .write_fixture(move |tx, s| {
                tx.update(s.recipe)
                    .set(
                        crate::storage::UpdateRecipe::default()
                            .with_servings_owner(set_nullable(Some(6_i64)))
                            .with_deleted_at(set_nullable(Some(&ts_clone))),
                    )
                    .r#where(eq(s.recipe.id, &id_for_update))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();

        // Upstream modifies instructions; re-sync must update content in place WITHOUT
        // resurrecting the soft-deleted recipe or clearing servings_owner.
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=s",
            &json!({
                "meals": [{
                    "idMeal": "92001",
                    "strMeal": "Spiced Chickpea Stew",
                    "strCategory": "Vegetarian",
                    "strCountry": "Morocco",
                    "strInstructions": "Simmer chickpeas with cumin and lemon for 25 minutes.",
                    "strMealThumb": "",
                    "strTags": "Stew",
                    "strYoutube": "",
                    "strIngredient1": "Chickpeas",
                    "strMeasure1": "2 cups"
                }]
            }),
        );

        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);

        // Active listing still hides the soft-deleted recipe.
        let active = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert!(
            active.is_empty(),
            "background refresh must never resurrect an owner-deleted recipe"
        );

        // Hydrating directly shows updated step, same recipe ID, preserved servings_owner & deleted_at.
        let id_for_read = recipe_id.clone();
        let detail = env
            .db
            .read(move |tx, s| hydrate_recipe(tx, s, &id_for_read, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(detail.id, recipe_id);
        assert_eq!(detail.deleted_at.as_deref(), Some(deleted_ts.as_str()));
        assert_eq!(detail.servings, Some(6));
        assert_eq!(
            detail.steps[0].text,
            "Simmer chickpeas with cumin and lemon for 25 minutes."
        );

        let all_including_deleted = env
            .db
            .read(|tx, s| {
                list_recipe_summaries(
                    tx,
                    s,
                    &ListFilter {
                        include_deleted: true,
                        ..ListFilter::default()
                    },
                )
            })
            .await
            .unwrap();
        assert_eq!(all_including_deleted.len(), 1);
    }

    /// Rows stored by older code (here: Miscellaneous mapped to `main`, a stale line usage and
    /// key) are brought in line with current code by the next refresh, although TheMealDB
    /// sends exactly the same meal.
    #[tokio::test]
    async fn themealdb_refresh_rederives_stored_fields_from_unchanged_source_data() {
        use crate::storage::{
            SelectDish, SelectRecipe, SelectRecipeIngredient, UpdateDish, UpdateRecipe,
            UpdateRecipeIngredient,
        };

        let env = setup("lib-mealdb-rederive");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=a",
            &json!({
                "meals": [{
                    "idMeal": "94001",
                    "strMeal": "Annatto Oil",
                    "strCategory": "Miscellaneous",
                    "strCountry": "Colombia",
                    "strInstructions": "Warm the oil with the seeds, then strain.",
                    "strMealThumb": "",
                    "strTags": "",
                    "strYoutube": "",
                    "strIngredient1": "Vegetable Oil",
                    "strMeasure1": "2 cups",
                    "strIngredient2": "Salt",
                    "strMeasure2": "To taste"
                }]
            }),
        );
        let lib = env.library();
        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);

        let read = |db: crate::storage::CoachDb| async move {
            db.read(|tx, s| {
                let recipe: SelectRecipe = tx.select(()).from(s.recipe).get()?.unwrap();
                let dish: SelectDish = tx
                    .select(())
                    .from(s.dish)
                    .r#where(eq(s.dish.id, &recipe.dish_id))
                    .get()?
                    .unwrap();
                let lines: Vec<SelectRecipeIngredient> = tx
                    .select(())
                    .from(s.recipe_ingredient)
                    .r#where(eq(s.recipe_ingredient.recipe_id, &recipe.id))
                    .all()?;
                Ok((recipe, dish, lines))
            })
            .await
            .unwrap()
        };
        let (fresh, fresh_dish, fresh_lines) = read(env.db.clone()).await;
        assert_eq!(
            fresh.course, None,
            "Miscellaneous says nothing about the course"
        );
        assert_eq!(fresh_dish.primary_course, None);
        let salt = fresh_lines
            .iter()
            .find(|line| line.line.contains("Salt"))
            .unwrap();
        assert_eq!(salt.usage, "toTaste");

        // What an older build stored for the same meal.
        let (recipe_id, dish_id, salt_id) = (fresh.id.clone(), fresh.dish_id.clone(), salt.id);
        env.db
            .write_fixture(move |tx, s| {
                tx.update(s.recipe)
                    .set(UpdateRecipe::default().with_course(set_nullable(Some("main"))))
                    .r#where(eq(s.recipe.id, &recipe_id))
                    .execute()?;
                tx.update(s.dish)
                    .set(UpdateDish::default().with_primary_course(set_nullable(Some("main"))))
                    .r#where(eq(s.dish.id, &dish_id))
                    .execute()?;
                tx.update(s.recipe_ingredient)
                    .set(
                        UpdateRecipeIngredient::default()
                            .with_usage("needed")
                            .with_name_key(set_nullable(Some("stale"))),
                    )
                    .r#where(eq(s.recipe_ingredient.id, salt_id))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();

        // Same upstream data, next refresh.
        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);
        let (after, after_dish, after_lines) = read(env.db.clone()).await;
        assert_eq!(after.id, fresh.id, "the same variation, updated in place");
        assert_eq!(after.course, None);
        assert_eq!(after_dish.primary_course, None);
        let salt = after_lines.iter().find(|line| line.id == salt_id).unwrap();
        assert_eq!(
            (salt.usage.as_str(), salt.name_key.as_deref()),
            ("toTaste", Some("salt"))
        );

        // Nothing left to re-derive: a further refresh writes nothing.
        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);
        let (again, again_dish, _) = read(env.db.clone()).await;
        assert_eq!(again.updated_at, after.updated_at);
        assert_eq!(again_dish.updated_at, after_dish.updated_at);
    }

    #[tokio::test]
    async fn importing_synced_themealdb_url_dedupes_across_sources_via_canonical_url() {
        let env = setup("lib-mealdb-import-dedupe");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=c",
            &json!({
                "meals": [{
                    "idMeal": "93001",
                    "strMeal": "Callaloo Greens Stew",
                    "strCategory": "Side",
                    "strCountry": "Dominica",
                    "strInstructions": "Simmer greens with coconut milk.",
                    "strMealThumb": "",
                    "strTags": "Greens",
                    "strYoutube": "",
                    "strIngredient1": "Dasheen Leaves",
                    "strMeasure1": "1 lb"
                }]
            }),
        );

        let lib = env.library();
        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);

        let synced = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert_eq!(synced.len(), 1);
        let synced_id = synced[0].id.clone();

        // Now import the same meal URL (with www. and tracking query) through POST /v1/recipes/import.
        let import_fetcher = FakeFetcher::default();
        let recipes = crate::recipes::Recipes::new(
            env.db.clone(),
            env.images.clone(),
            import_fetcher.clone(),
        )
        .unwrap();
        let response = crate::recipes::import(
            State(recipes),
            Json(crate::recipes::ImportRequest {
                request_id: "import-mealdb-93001".into(),
                url: "https://www.themealdb.com/meal/93001?utm_source=share#top".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["id"], synced_id);
        assert_eq!(body["importOutcome"], "existingSource");
        assert_eq!(
            import_fetcher.calls(),
            0,
            "canonical URL dedupe must hit before fetching"
        );
    }

    #[tokio::test]
    async fn themealdb_uses_configured_api_key() {
        let env = setup("lib-mealdb-custom-key");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/custom-key/search.php?f=t",
            &json!({
                "meals": [{
                    "idMeal": "94001",
                    "strMeal": "Tamarind Glazed Tofu",
                    "strCategory": "Vegan",
                    "strCountry": "Thailand",
                    "strInstructions": "Pan sear tofu and toss with tamarind glaze.",
                    "strMealThumb": "",
                    "strTags": "Vegan",
                    "strYoutube": "",
                    "strIngredient1": "Firm Tofu",
                    "strMeasure1": "14 oz"
                }]
            }),
        );

        let lib = env.library_with("custom-key", None, fast_wayback_config(None));

        assert_eq!(lib.run_source_now("themealdb").await.unwrap(), 1);
        let summaries = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].name, "Tamarind Glazed Tofu");
        assert_eq!(summaries[0].cuisine.as_deref(), Some("thai"));
    }

    #[tokio::test]
    async fn refresh_endpoint_handles_accepted_idempotent_retry_conflict_and_validation() {
        let env = setup("lib-refresh-endpoint");
        let lib = env.library();

        // Disabled source rejected with 422.
        let disabled = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "req-disabled-001".into(),
                sources: Some(vec!["myplate".into()]),
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(disabled.0, StatusCode::UNPROCESSABLE_ENTITY);

        // Unknown source rejected with 422.
        let unknown = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "req-unknown-001".into(),
                sources: Some(vec!["not-a-source".into()]),
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(unknown.0, StatusCode::UNPROCESSABLE_ENTITY);

        // Non-refreshable source rejected with 422.
        let non_refresh = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "req-coach-001".into(),
                sources: Some(vec!["coach".into()]),
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(non_refresh.0, StatusCode::UNPROCESSABLE_ENTITY);

        // Valid request starts refresh (202 Accepted).
        let accepted = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "req-mealdb-001".into(),
                sources: Some(vec!["themealdb".into()]),
            }),
        )
        .await
        .unwrap();
        assert_eq!(accepted.status(), StatusCode::ACCEPTED);
        let body: Value = serde_json::from_slice(
            &axum::body::to_bytes(accepted.into_body(), usize::MAX)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(body["started"], json!(["themealdb"]));

        // Exact retry with same requestId returns 200 OK.
        let retry = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "req-mealdb-001".into(),
                sources: Some(vec!["themealdb".into()]),
            }),
        )
        .await
        .unwrap();
        assert_eq!(retry.status(), StatusCode::OK);

        // Reusing requestId with a different source payload returns 409 Conflict.
        let conflict = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "req-mealdb-001".into(),
                sources: None,
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(conflict.0, StatusCode::CONFLICT);

        // Wait for the spawned zero-delay background task to finish before cleanup.
        assert_eq!(ended(&lib, "themealdb").await.status, "succeeded");
    }

    /// On a full disk a refresh can't even save that it failed. It must not count as running
    /// for ever, or hold up anything else that uses the database.
    #[tokio::test]
    async fn a_refresh_that_cannot_save_its_end_can_be_started_again() {
        let env = setup("lib-refresh-unsaved");
        let lib = env.library();
        let (entered, release) = (
            Arc::new(tokio::sync::Notify::new()),
            Arc::new(tokio::sync::Notify::new()),
        );
        env.fake.sequence(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=a",
            vec![FakeOutcome::Gate(
                entered.clone(),
                release.clone(),
                Box::new(FakeOutcome::Ok(
                    "application/json".into(),
                    br#"{"meals":null}"#.to_vec(),
                )),
            )],
        );
        let refresh = async |request_id: &str| {
            refresh_sources(
                State(lib.clone()),
                Json(RefreshRequest {
                    request_id: request_id.into(),
                    sources: Some(vec!["themealdb".into()]),
                }),
            )
            .await
            .map_or_else(|error| error.0, |response| response.status())
        };

        assert_eq!(refresh("req-unsaved-001").await, StatusCode::ACCEPTED);
        tokio::time::timeout(STUCK, entered.notified())
            .await
            .expect("the refresh never asked for its first page");
        assert_eq!(refresh("req-unsaved-002").await, StatusCode::CONFLICT);

        env.db.refuse_writes(true).await;
        release.notify_one();
        assert_eq!(ended(&lib, "themealdb").await.status, "interrupted");
        assert_eq!(
            source_row(&env.db, "themealdb").await.status,
            "running",
            "this test is about an end that wasn't saved"
        );

        env.db.refuse_writes(false).await;
        assert_eq!(refresh("req-unsaved-003").await, StatusCode::ACCEPTED);
        assert_eq!(ended(&lib, "themealdb").await.status, "succeeded");
    }

    #[tokio::test]
    async fn startup_autoload_honors_disable_flag_and_runs_only_pending_enabled_sources() {
        assert!(autoload_enabled_from(None));
        assert!(autoload_enabled_from(Some("1")));
        assert!(autoload_enabled_from(Some("true")));
        assert!(!autoload_enabled_from(Some("0")));
        assert!(!autoload_enabled_from(Some(" false ")));
        assert!(!autoload_enabled_from(Some("OFF")));

        let env = setup("lib-autoload");
        env.fake.json(
            "https://www.themealdb.com/api/json/v1/1/search.php?f=b",
            &json!({
                "meals": [{
                    "idMeal": "95001",
                    "strMeal": "Black Bean Soup",
                    "strCategory": "Vegan",
                    "strCountry": "Mexico",
                    "strInstructions": "Simmer black beans with garlic and cumin.",
                    "strMealThumb": "",
                    "strTags": "Soup",
                    "strYoutube": "",
                    "strIngredient1": "Black Beans",
                    "strMeasure1": "2 cups"
                }]
            }),
        );
        let lib = env.library();

        // Disabled autoload does not touch the network or start any source.
        assert!(lib.start_autoload(false).unwrap().is_empty());
        assert_eq!(env.fake.calls(), 0);

        // Enabled autoload starts only enabled pending refreshable sources (themealdb, not disabled myplate).
        let started = lib.start_autoload(true).unwrap();
        assert_eq!(started, vec!["themealdb"]);

        let mealdb = ended(&lib, "themealdb").await;
        assert_eq!(
            (mealdb.status.as_str(), mealdb.item_count),
            ("succeeded", 1)
        );

        // Subsequent restart after success does not re-trigger autoload.
        let calls_after_first = env.fake.calls();
        assert!(lib.start_autoload(true).unwrap().is_empty());
        assert_eq!(env.fake.calls(), calls_after_first);
    }

    #[test]
    fn wayback_backoff_doubles_and_caps_cleanly() {
        let base = Duration::from_secs(2);
        let max = Duration::from_secs(60);
        assert_eq!(myplate::backoff_delay(base, max, 0), Duration::from_secs(2));
        assert_eq!(myplate::backoff_delay(base, max, 1), Duration::from_secs(4));
        assert_eq!(myplate::backoff_delay(base, max, 2), Duration::from_secs(8));
        assert_eq!(
            myplate::backoff_delay(base, max, 3),
            Duration::from_secs(16)
        );
        assert_eq!(
            myplate::backoff_delay(base, max, 4),
            Duration::from_secs(32)
        );
        assert_eq!(
            myplate::backoff_delay(base, max, 5),
            Duration::from_secs(60)
        );
        assert_eq!(
            myplate::backoff_delay(base, max, 40),
            Duration::from_secs(60)
        );
        assert_eq!(
            myplate::backoff_delay(Duration::ZERO, max, 3),
            Duration::ZERO
        );
    }

    fn minimal_myplate_html(slug: &str, title: &str, ingredient: &str) -> String {
        format!(
            r#"<!doctype html>
<html>
<head>
  <link rel="canonical" href="https://www.myplate.gov/recipes/myplate-cnpp/{slug}" />
</head>
<body>
  <h1 class="mp-recipe-full__title">{title}</h1>
  <div class="mp-recipe-full__detail--yield">
    <span class="mp-recipe-full__detail--data">4 Servings</span>
  </div>
  <div class="field--name-field-ingredients">
    <ul><li class="field__item">{ingredient}</li></ul>
  </div>
  <div class="field--name-field-instructions">
    <div class="field__item"><ol><li>Combine ingredients and serve.</li></ol></div>
  </div>
</body>
</html>"#
        )
    }

    #[tokio::test]
    async fn myplate_wayback_loader_parses_2021_and_2024_markup_caches_images_and_rejects_myplate_food()
     {
        let env = setup("lib-myplate-wayback");
        let cnpp_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[0]);
        let snap_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[1]);

        // CNPP CDX returns a 2021 capture (no JSON-LD, relative image path), a bare prefix index
        // URL, a myplate.food decoy (both skipped by CDX filter), plus one capture whose HTML has
        // a forbidden canonical link.
        env.fake.json(
            &cnpp_cdx,
            &json!([
                ["timestamp", "original"],
                [
                    "20210115211000",
                    "https://www.myplate.gov/recipes/myplate-cnpp/"
                ],
                [
                    "20210115211012",
                    "https://www.myplate.gov/recipes/myplate-cnpp/apple-banana-salad"
                ],
                [
                    "20240101000000",
                    "https://myplate.food/recipes/decoy-must-be-ignored"
                ],
                [
                    "20210115211015",
                    "https://www.myplate.gov/recipes/myplate-cnpp/canonical-decoy"
                ]
            ]),
        );
        // SNAP CDX returns a 2024 capture with JSON-LD + external azureedge image.
        env.fake.json(
            &snap_cdx,
            &json!([
                ["timestamp", "original"],
                [
                    "20240927112546",
                    "https://www.myplate.gov/recipes/supplemental-nutrition-assistance-program-snap/3-can-chili"
                ]
            ]),
        );

        let html_2021 = r#"<!doctype html>
<html>
<head>
  <link rel="canonical" href="https://www.myplate.gov/recipes/myplate-cnpp/apple-banana-salad" />
</head>
<body>
  <h1 class="mp-recipe-full__title">Apple Banana Salad</h1>
  <div class="mp-recipe-full__description">Crisp apples and bananas tossed with greens.</div>
  <div class="field--name-field-recipe-image">
    <img src="/sites/default/files/apple-salad.jpg" alt="Apple Banana Salad" />
  </div>
  <div class="mp-recipe-full__detail--yield">
    <span class="mp-recipe-full__detail--data">4 Servings</span>
  </div>
  <div class="mp-recipe-full__detail--prep-time">
    <span class="mp-recipe-full__detail--data">15 minutes</span>
  </div>
  <div class="field--name-field-ingredients">
    <ul>
      <li class="field__item">2 ripe bananas</li>
      <li class="field__item">2 medium apples, sliced</li>
    </ul>
    <b>For the Dressing</b>
    <ul>
      <li class="field__item">2 tbsp lemon juice</li>
    </ul>
  </div>
  <div class="field--name-field-instructions">
    <div class="field__item"><ol><li>Slice fruit.</li><li>Toss with dressing.</li></ol></div>
  </div>
  <form class="mp-recipe-full__nutrition-form">
    <table>
      <tr><td>Total Calories</td><td>330</td></tr>
      <tr><td>Protein</td><td>10 g</td></tr>
      <tr><td>Carbohydrates</td><td>42 g</td></tr>
      <tr><td>Dietary Fiber</td><td>8 g</td></tr>
    </table>
  </form>
</body>
</html>"#;

        let html_canonical_decoy = r#"<!doctype html>
<html><head><link rel="canonical" href="https://myplate.food/recipes/stolen" /></head>
<body><h1>Stolen</h1><div class="field--name-field-ingredients"><ul><li>1 cup water</li></ul></div></body></html>"#;

        let html_2024 = r#"<!doctype html>
<html>
<head>
  <script type="application/ld+json">
  {
    "@context": "https://schema.org",
    "@graph": [{
      "@type": "Recipe",
      "@id": "https://www.myplate.gov/recipes/supplemental-nutrition-assistance-program-snap/3-can-chili",
      "name": "3-Can Chili",
      "description": "Quick pantry chili.",
      "recipeYield": "6",
      "prepTime": "PT10S"
    }]
  }
  </script>
</head>
<body>
  <div class="field--name-field-recipe-image">
    <img src="https://myplate-prod.azureedge.us/sites/default/files/Chili.jpg" alt="3-Can Chili" />
  </div>
  <div class="mp-recipe-full__detail--yield">
    <span class="mp-recipe-full__detail--data">6 Servings</span>
  </div>
  <div class="field--name-field-ingredients">
    <ul>
      <li class="field__item">1 can black beans, drained</li>
      <li class="field__item">1 can crushed tomatoes</li>
    </ul>
  </div>
  <div class="field--name-field-instructions">
    <div class="field__item"><ol><li>Combine cans in a pot and heat through.</li></ol></div>
  </div>
  <div class="field--name-field-recipe-serving-size">Serving Size: 1 cup</div>
  <form class="mp-recipe-full__nutrition-form">
    <table>
      <tr><td>Total Calories</td><td>118</td></tr>
      <tr><td>Protein</td><td>6 g</td></tr>
      <tr><td>Sodium</td><td>215 mg</td></tr>
    </table>
  </form>
</body>
</html>"#;

        env.fake.html(
            "https://web.archive.org/web/20210115211012id_/https://www.myplate.gov/recipes/myplate-cnpp/apple-banana-salad",
            html_2021,
        );
        env.fake.html(
            "https://web.archive.org/web/20210115211015id_/https://www.myplate.gov/recipes/myplate-cnpp/canonical-decoy",
            html_canonical_decoy,
        );
        env.fake.html(
            "https://web.archive.org/web/20240927112546id_/https://www.myplate.gov/recipes/supplemental-nutrition-assistance-program-snap/3-can-chili",
            html_2024,
        );
        // 2024 image succeeds via Wayback im_; 2021 relative image 404s gracefully.
        env.fake.bytes(
            "https://web.archive.org/web/20240927112546im_/https://myplate-prod.azureedge.us/sites/default/files/Chili.jpg",
            "image/jpeg",
            JPEG,
        );
        env.fake.status(
            "https://web.archive.org/web/20210115211012im_/https://www.myplate.gov/sites/default/files/apple-salad.jpg",
            404,
        );

        let lib = env.library_with("1", None, fast_wayback_config(None));
        let count = lib.run_source_now("myplate").await.unwrap();
        assert_eq!(count, 2, "only genuine myplate.gov pages should ingest");

        let summaries = env
            .db
            .read(|tx, s| list_recipe_summaries(tx, s, &ListFilter::default()))
            .await
            .unwrap();
        assert_eq!(summaries.len(), 2);

        let chili_id = summaries
            .iter()
            .find(|r| r.name == "3-Can Chili")
            .unwrap()
            .id
            .clone();
        let chili = env
            .db
            .read(move |tx, s| hydrate_recipe(tx, s, &chili_id, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(chili.servings, Some(6));
        assert_eq!(
            chili.total_minutes, None,
            "must ignore broken PT10S JSON-LD"
        );
        assert!(
            chili.image_url.is_some(),
            "archived image must be cached into media dir"
        );
        assert_eq!(
            chili
                .declared_nutrition
                .as_ref()
                .and_then(|n| n.per_serving.kcal),
            Some(118.0)
        );

        let salad_id = summaries
            .iter()
            .find(|r| r.name == "Apple Banana Salad")
            .unwrap()
            .id
            .clone();
        let salad = env
            .db
            .read(move |tx, s| hydrate_recipe(tx, s, &salad_id, None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(salad.servings, Some(4));
        assert_eq!(salad.prep_minutes, Some(15));
        assert_eq!(salad.ingredients.len(), 3);
        assert_eq!(salad.steps.len(), 2);
        assert_eq!(
            salad.image_url, None,
            "missing Wayback image must fail gracefully without blocking recipe ingestion"
        );
        assert_eq!(
            salad.image_source_url.as_deref(),
            Some("https://www.myplate.gov/sites/default/files/apple-salad.jpg")
        );

        // Re-running after completion is idempotent with zero redundant CDX or page requests.
        let calls_after_complete = env.fake.calls();
        let count_again = lib.run_source_now("myplate").await.unwrap();
        assert_eq!(count_again, 2);
        assert_eq!(
            env.fake.calls(),
            calls_after_complete,
            "completed Wayback sync must not redo CDX or re-fetch completed captures"
        );
    }

    #[tokio::test]
    async fn myplate_wayback_retries_429_503_and_timeouts_with_backoff() {
        let env = setup("lib-myplate-backoff");
        let cnpp_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[0]);
        let snap_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[1]);

        // CNPP CDX returns 429, then 503, then 200 JSON.
        let cnpp_json = json!([
            ["timestamp", "original"],
            [
                "20230501120000",
                "https://www.myplate.gov/recipes/myplate-cnpp/lemon-lentil-soup"
            ]
        ])
        .to_string()
        .into_bytes();
        env.fake.sequence(
            &cnpp_cdx,
            vec![
                FakeOutcome::Status(429),
                FakeOutcome::Status(503),
                FakeOutcome::Ok("application/json".into(), cnpp_json),
            ],
        );
        env.fake
            .json(&snap_cdx, &json!([["timestamp", "original"]]));

        let soup_url = "https://web.archive.org/web/20230501120000id_/https://www.myplate.gov/recipes/myplate-cnpp/lemon-lentil-soup";
        let soup_html =
            minimal_myplate_html("lemon-lentil-soup", "Lemon Lentil Soup", "1 cup lentils");
        // Page fetch first times out (exceeds 40ms test timeout), then hits 503, then succeeds.
        env.fake.sequence(
            soup_url,
            vec![
                FakeOutcome::Delay(
                    Duration::from_millis(120),
                    Box::new(FakeOutcome::Ok(
                        "text/html".into(),
                        soup_html.as_bytes().to_vec(),
                    )),
                ),
                FakeOutcome::Status(503),
                FakeOutcome::Ok("text/html".into(), soup_html.into_bytes()),
            ],
        );

        let mut cfg = fast_wayback_config(None);
        cfg.backoff_base = Duration::from_millis(1);
        cfg.backoff_max = Duration::from_millis(8);
        cfg.fetch_timeout = Duration::from_millis(40);
        cfg.max_retries = 3;

        let lib = env.library_with("1", None, cfg);
        let count = lib.run_source_now("myplate").await.unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            env.fake.calls_for(&cnpp_cdx),
            3,
            "CDX should retry 429 & 503"
        );
        assert_eq!(
            env.fake.calls_for(soup_url),
            3,
            "page fetch should retry timeout & 503"
        );
    }

    #[tokio::test]
    async fn myplate_wayback_checkpoints_cdx_and_resumes_page_cursor_across_failures_and_restarts()
    {
        let env = setup("lib-myplate-resume");
        let cnpp_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[0]);
        let snap_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[1]);

        let page1_url = "https://web.archive.org/web/20220101000001id_/https://www.myplate.gov/recipes/myplate-cnpp/oat-muffins";
        let page2_url = "https://web.archive.org/web/20220101000002id_/https://www.myplate.gov/recipes/myplate-cnpp/gone-recipe";
        let page3_url = "https://web.archive.org/web/20220101000003id_/https://www.myplate.gov/recipes/supplemental-nutrition-assistance-program-snap/berry-parfait";

        // Run 1: CNPP CDX succeeds (2 URLs), SNAP CDX exhausts 503 retries -> Run 1 fails.
        env.fake.json(
            &cnpp_cdx,
            &json!([
                ["timestamp", "original"],
                [
                    "20220101000001",
                    "https://www.myplate.gov/recipes/myplate-cnpp/oat-muffins"
                ],
                [
                    "20220101000002",
                    "https://www.myplate.gov/recipes/myplate-cnpp/gone-recipe"
                ]
            ]),
        );
        env.fake.status(&snap_cdx, 503);

        let mut cfg = fast_wayback_config(None);
        cfg.max_retries = 1;
        let lib = env.library_with("1", None, cfg.clone());

        let err1 = lib.run_source_now("myplate").await.unwrap_err();
        assert!(
            err1.contains("Wayback CDX failed"),
            "unexpected error: {err1}"
        );
        assert_eq!(env.fake.calls_for(&cnpp_cdx), 1);
        assert_eq!(env.fake.calls_for(&snap_cdx), 2);

        // Run 2: SNAP CDX now succeeds; page 1 succeeds, page 2 is permanent 404 (skipped),
        // page 3 hits transient 503 across retries -> Run 2 pauses with error at 2/3 done.
        env.fake.json(
            &snap_cdx,
            &json!([
                ["timestamp", "original"],
                [
                    "20220101000003",
                    "https://www.myplate.gov/recipes/supplemental-nutrition-assistance-program-snap/berry-parfait"
                ]
            ]),
        );
        env.fake.html(
            page1_url,
            &minimal_myplate_html("oat-muffins", "Oat Muffins", "2 cups oats"),
        );
        env.fake.status(page2_url, 404);
        env.fake.status(page3_url, 503);

        let err2 = lib.run_source_now("myplate").await.unwrap_err();
        assert!(
            err2.contains("1 capture(s) remaining"),
            "unexpected error: {err2}"
        );
        // CNPP CDX was NEVER re-queried on Run 2!
        assert_eq!(env.fake.calls_for(&cnpp_cdx), 1);
        assert_eq!(env.fake.calls_for(&snap_cdx), 3);
        assert_eq!(env.fake.calls_for(page1_url), 1);
        assert_eq!(env.fake.calls_for(page2_url), 1);
        assert_eq!(env.fake.calls_for(page3_url), 2);

        let Json(mid_list) = list_sources(State(lib.clone())).await.unwrap();
        let mid = mid_list.sources.iter().find(|s| s.id == "myplate").unwrap();
        assert_eq!(mid.status, "failed");
        assert_eq!(mid.phase.as_deref(), Some("recipes"));
        assert_eq!(mid.done, 2);
        assert_eq!(mid.total, Some(3));
        assert_eq!(mid.item_count, 1);

        // Enable myplate + simulate server restart while status was 'running'.
        let _ = patch_source(
            State(lib.clone()),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: mid.version,
                enabled: true,
            }),
        )
        .await
        .unwrap();
        env.db
            .write(|tx, s| {
                tx.update(s.data_source)
                    .set(UpdateDataSource::default().with_status("running"))
                    .r#where(eq(s.data_source.id, "myplate"))
                    .execute()?;
                tx.update(s.data_source)
                    .set(UpdateDataSource::default().with_status("succeeded"))
                    .r#where(eq(s.data_source.id, "themealdb"))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();

        // Fresh Library instance after restart marks myplate 'interrupted' and MUST NOT autoload it.
        let lib_restarted = env.library_with("1", None, cfg);
        let Json(after_restart) = list_sources(State(lib_restarted.clone())).await.unwrap();
        let mp_restart = after_restart
            .sources
            .iter()
            .find(|s| s.id == "myplate")
            .unwrap();
        assert!(mp_restart.enabled);
        assert_eq!(mp_restart.status, "interrupted");
        assert_eq!(mp_restart.done, 2);
        assert_eq!(mp_restart.total, Some(3));

        let autoloaded = lib_restarted.start_autoload(true).unwrap();
        assert!(
            autoloaded.is_empty(),
            "myplate must never autoload on startup even when enabled and interrupted"
        );

        // Run 3 (explicit resume): page 3 now succeeds. Verify 0 CDX calls and 0 refetches of
        // pages 1 & 2!
        env.fake.html(
            page3_url,
            &minimal_myplate_html("berry-parfait", "Berry Parfait", "1 cup yogurt"),
        );
        let count = lib_restarted.run_source_now("myplate").await.unwrap();
        assert_eq!(count, 2);
        assert_eq!(
            env.fake.calls_for(&cnpp_cdx),
            1,
            "must not redo CNPP CDX on resume"
        );
        assert_eq!(
            env.fake.calls_for(&snap_cdx),
            3,
            "must not redo SNAP CDX on resume"
        );
        assert_eq!(
            env.fake.calls_for(page1_url),
            1,
            "must not re-fetch already ingested page 1"
        );
        assert_eq!(
            env.fake.calls_for(page2_url),
            1,
            "must not re-fetch already skipped 404 page 2"
        );
        assert_eq!(env.fake.calls_for(page3_url), 3);

        let Json(done_list) = list_sources(State(lib_restarted)).await.unwrap();
        let done_mp = done_list
            .sources
            .iter()
            .find(|s| s.id == "myplate")
            .unwrap();
        assert_eq!(done_mp.status, "succeeded");
        assert_eq!(done_mp.phase, None);
        assert_eq!(done_mp.done, 3);
        assert_eq!(done_mp.total, Some(3));
        assert_eq!(done_mp.item_count, 2);
    }

    #[tokio::test]
    async fn myplate_enabled_stays_manual_and_pauses_cleanly_when_disabled_mid_run() {
        let env = setup("lib-myplate-pause");
        let lib = env.library();

        // Mark themealdb already synced so start_autoload tests myplate in isolation.
        env.db
            .write(|tx, s| {
                tx.update(s.data_source)
                    .set(UpdateDataSource::default().with_status("succeeded"))
                    .r#where(eq(s.data_source.id, "themealdb"))
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();

        // Owner enables myplate via PATCH; startup autoload must still skip it.
        let Json(enabled) = patch_source(
            State(lib.clone()),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: 1,
                enabled: true,
            }),
        )
        .await
        .unwrap();
        assert!(enabled.enabled);
        let started = lib.start_autoload(true).unwrap();
        assert!(
            started.is_empty(),
            "enabling myplate must not trigger startup autoload"
        );

        let cnpp_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[0]);
        let snap_cdx = myplate::wayback_cdx_url(myplate::WAYBACK_PREFIXES[1]);
        let page1_url = "https://web.archive.org/web/20230101000001id_/https://www.myplate.gov/recipes/myplate-cnpp/corn-salsa";
        let page2_url = "https://web.archive.org/web/20230101000002id_/https://www.myplate.gov/recipes/myplate-cnpp/black-bean-tacos";

        env.fake.json(
            &cnpp_cdx,
            &json!([
                ["timestamp", "original"],
                [
                    "20230101000001",
                    "https://www.myplate.gov/recipes/myplate-cnpp/corn-salsa"
                ],
                [
                    "20230101000002",
                    "https://www.myplate.gov/recipes/myplate-cnpp/black-bean-tacos"
                ]
            ]),
        );
        env.fake
            .json(&snap_cdx, &json!([["timestamp", "original"]]));

        let page1_entered = Arc::new(tokio::sync::Notify::new());
        let page1_release = Arc::new(tokio::sync::Notify::new());
        env.fake.sequence(
            page1_url,
            vec![FakeOutcome::Gate(
                page1_entered.clone(),
                page1_release.clone(),
                Box::new(FakeOutcome::Ok(
                    "text/html".into(),
                    minimal_myplate_html("corn-salsa", "Corn Salsa", "2 cups corn").into_bytes(),
                )),
            )],
        );
        env.fake.html(
            page2_url,
            &minimal_myplate_html("black-bean-tacos", "Black Bean Tacos", "1 can black beans"),
        );

        // Start myplate sync in background, wait deterministically until page 1 is in flight,
        // disable myplate via PATCH, then release page 1.
        let runner = lib.clone();
        let mut handle = tokio::spawn(async move { runner.run_source_now("myplate").await });
        reached(&page1_entered, &mut handle).await;
        let _ = patch_source(
            State(lib.clone()),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: enabled.version,
                enabled: false,
            }),
        )
        .await
        .unwrap();
        page1_release.notify_one();

        let paused_count = finished(handle).await;
        assert_eq!(paused_count, 1);
        assert_eq!(
            env.fake.calls_for(page2_url),
            0,
            "sync must stop before fetching page 2 once disabled"
        );

        let Json(paused_list) = list_sources(State(lib.clone())).await.unwrap();
        let mp = paused_list
            .sources
            .iter()
            .find(|s| s.id == "myplate")
            .unwrap();
        assert_eq!(mp.status, "interrupted");
        assert_eq!(mp.done, 1);
        assert_eq!(mp.total, Some(2));
        assert_eq!(mp.error, None);

        // Re-enable and resume: fetches only page 2 with zero CDX calls.
        let _ = patch_source(
            State(lib.clone()),
            Path("myplate".into()),
            Json(PatchSourceRequest {
                version: mp.version,
                enabled: true,
            }),
        )
        .await
        .unwrap();
        let final_count = lib.run_source_now("myplate").await.unwrap();
        assert_eq!(final_count, 2);
        assert_eq!(env.fake.calls_for(&cnpp_cdx), 1);
        assert_eq!(env.fake.calls_for(page1_url), 1);
        assert_eq!(env.fake.calls_for(page2_url), 1);
    }

    #[tokio::test]
    async fn themealdb_batches_large_letter_writes_so_reads_are_not_starved() {
        let env = setup("lib-mealdb-batches");
        let lib = env.library();

        let make_meal = |id: usize, name: &str| {
            json!({
                "idMeal": format!("{id}"),
                "strMeal": name,
                "strCategory": "Chicken",
                "strArea": "American",
                "strInstructions": format!("Season {name} (#{id}) well.\nCook until tender.\nServe warm."),
                "strMealThumb": null,
                "strTags": "Weeknight",
                "strIngredient1": format!("Cut{id} chicken thighs"),
                "strMeasure1": "2 lb",
                "strIngredient2": "Yellow onion",
                "strMeasure2": "1 large",
                "strIngredient3": "Garlic",
                "strMeasure3": "3 cloves",
                "strIngredient4": "Olive oil",
                "strMeasure4": "2 tbsp",
                "strIngredient5": "Paprika",
                "strMeasure5": "1 tsp",
                "strIngredient6": "Cumin",
                "strMeasure6": "1 tsp",
                "strIngredient7": "Tomato paste",
                "strMeasure7": "2 tbsp",
                "strIngredient8": "Chicken stock",
                "strMeasure8": "1 cup",
                "strIngredient9": "Salt",
                "strMeasure9": "1 tsp",
                "strIngredient10": "Black pepper",
                "strMeasure10": "1/2 tsp"
            })
        };

        // Pre-populate 100 distinct recipes so dish grouping scans a non-trivial catalog,
        // matching the fresh-DB autoload state when large letters ('c', 's') arrive.
        let seed_meals: Vec<serde_json::Value> = (0..100)
            .map(|i| make_meal(10_000 + i, &format!("Alpha{i} Bowl")))
            .collect();
        let big_letter_meals: Vec<serde_json::Value> = (0..60)
            .map(|i| make_meal(20_000 + i, &format!("Sierra{i} Skillet")))
            .collect();

        for ch in ('a'..='z').chain('0'..='9') {
            let url = format!("https://www.themealdb.com/api/json/v1/1/search.php?f={ch}");
            if ch == 'a' {
                env.fake.json(&url, &json!({ "meals": seed_meals }));
            } else if ch != 's' {
                env.fake.json(&url, &json!({ "meals": null }));
            }
        }

        let s_url = "https://www.themealdb.com/api/json/v1/1/search.php?f=s";
        let s_entered = Arc::new(tokio::sync::Notify::new());
        let s_release = Arc::new(tokio::sync::Notify::new());
        let s_body = serde_json::to_vec(&json!({ "meals": big_letter_meals })).unwrap();
        env.fake.sequence(
            s_url,
            vec![FakeOutcome::Gate(
                s_entered.clone(),
                s_release.clone(),
                Box::new(FakeOutcome::Ok("application/json".into(), s_body)),
            )],
        );

        let runner = lib.clone();
        let mut sync_task = tokio::spawn(async move { runner.run_source_now("themealdb").await });

        // Wait until the 100-recipe 'a' seed is done and letter 's' is about to return 60 meals.
        reached(&s_entered, &mut sync_task).await;

        let done_flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reader_done = done_flag.clone();
        let reader_db = env.db.clone();
        let reader_task = tokio::spawn(async move {
            let mut max_wait = Duration::ZERO;
            let mut saw_intermediate_batch = false;
            let mut reads = 0usize;
            while !reader_done.load(std::sync::atomic::Ordering::Acquire) {
                let start = std::time::Instant::now();
                let count: i64 = reader_db
                    .read(|tx, s| {
                        let rows: Vec<crate::storage::SelectRecipe> = tx
                            .select(())
                            .from(s.recipe)
                            .r#where(drizzle::core::expr::is_null(s.recipe.deleted_at))
                            .all()?;
                        Ok(rows.len() as i64)
                    })
                    .await
                    .unwrap();
                let elapsed = start.elapsed();
                if elapsed > max_wait {
                    max_wait = elapsed;
                }
                reads += 1;
                if (101..160).contains(&count) {
                    saw_intermediate_batch = true;
                }
                tokio::task::yield_now().await;
            }
            (reads, max_wait, saw_intermediate_batch)
        });

        let began = std::time::Instant::now();
        s_release.notify_one();
        let synced = finished(sync_task).await;
        let whole_letter = began.elapsed();
        done_flag.store(true, std::sync::atomic::Ordering::Release);
        let (reads, max_wait, saw_intermediate_batch) = tokio::time::timeout(STUCK, reader_task)
            .await
            .expect("a read is stuck")
            .unwrap();

        assert_eq!(synced, 160);
        assert!(reads > 0);
        assert!(
            saw_intermediate_batch,
            "concurrent reads must interleave between batches during a 60-meal letter ingest"
        );
        // Twelve batches, and a read waits for about one of them. Measured against the letter itself,
        // because on a busy PC everything takes longer.
        assert!(
            max_wait < whole_letter / 2,
            "a read waited {max_wait:?} of the {whole_letter:?} that the letter took"
        );
    }

    // ---- USDA FoodData Central ----

    use crate::storage::{SelectFdcFood, SelectIngredientFdcMap};
    use fdc::fixtures::{FOUNDATION_JSON, SR_LEGACY_JSON, zip};

    async fn source_row(db: &CoachDb, id: &'static str) -> SelectDataSource {
        db.read(move |tx, s| {
            tx.select(())
                .from(s.data_source)
                .r#where(eq(s.data_source.id, id))
                .get()
        })
        .await
        .unwrap()
        .unwrap()
    }

    async fn foods(db: &CoachDb) -> Vec<(i64, bool)> {
        let mut rows: Vec<(i64, bool)> = db
            .read(|tx, s| tx.select(()).from(s.fdc_food).all::<SelectFdcFood, _, _>())
            .await
            .unwrap()
            .into_iter()
            .map(|food| (food.fdc_id, food.retired))
            .collect();
        rows.sort_unstable();
        rows
    }

    async fn links(db: &CoachDb) -> HashMap<String, (i64, String)> {
        db.read(|tx, s| {
            tx.select(())
                .from(s.ingredient_fdc_map)
                .all::<SelectIngredientFdcMap, _, _>()
        })
        .await
        .unwrap()
        .into_iter()
        .map(|row| (row.canonical_ingredient_id, (row.fdc_id, row.origin)))
        .collect()
    }

    async fn enable(lib: &Library, id: &'static str) {
        let version = source_row(&lib.db, id).await.version;
        let Json(_) = patch_source(
            State(lib.clone()),
            Path(id.into()),
            Json(PatchSourceRequest {
                version,
                enabled: true,
            }),
        )
        .await
        .unwrap();
    }

    fn sr_without(descriptions: &[&str]) -> String {
        let mut json: Value = serde_json::from_str(SR_LEGACY_JSON).unwrap();
        json["SRLegacyFoods"]
            .as_array_mut()
            .unwrap()
            .retain(|food| !descriptions.contains(&food["description"].as_str().unwrap()));
        json.to_string()
    }

    #[tokio::test]
    async fn fdc_sources_wait_for_the_owner_then_load_link_and_retire_cc0_foods() {
        let env = setup("lib-fdc");
        let lib = env.library();

        let Json(list) = list_sources(State(lib.clone())).await.unwrap();
        for id in ["fdcFoundation", "fdcSrLegacy"] {
            let source = list.sources.iter().find(|s| s.id == id).unwrap();
            assert!(!source.enabled, "{id} waits for the owner");
            assert!(source.credit.starts_with("U.S. Department of Agriculture"));
        }
        let refused = refresh_sources(
            State(lib.clone()),
            Json(RefreshRequest {
                request_id: "fdc-refresh-disabled".into(),
                sources: Some(vec!["fdcSrLegacy".into()]),
            }),
        )
        .await
        .err()
        .unwrap();
        assert_eq!(refused.0, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            SOURCES
                .iter()
                .filter(|spec| spec.kind == "foods")
                .all(|spec| !spec.autoload && !spec.default_enabled),
            "FoodData Central loads only when the owner asks"
        );

        // Ingredients recipes already use, before any FDC data exists.
        env.db
            .write(|tx, s| {
                for key in [
                    "onion",
                    "yellow onion",
                    "garlic",
                    "canola oil",
                    "salt",
                    "white rice",
                ] {
                    crate::ingredients::ensure(tx, s, key)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        assert!(links(&env.db).await.is_empty());

        enable(&lib, "fdcFoundation").await;
        enable(&lib, "fdcSrLegacy").await;
        env.fake.unreachable(fdc::SR_LEGACY_URL, "offline");
        assert_eq!(
            lib.run_source_now("fdcSrLegacy").await,
            Err("Couldn't reach fdc.nal.usda.gov.".to_owned())
        );
        assert_eq!(source_row(&env.db, "fdcSrLegacy").await.status, "failed");

        env.fake.bytes(
            fdc::FOUNDATION_URL,
            "application/zip",
            &zip("foundation.json", FOUNDATION_JSON),
        );
        env.fake.bytes(
            fdc::SR_LEGACY_URL,
            "application/zip",
            &zip("sr_legacy.json", SR_LEGACY_JSON),
        );
        assert_eq!(lib.run_source_now("fdcFoundation").await, Ok(2));
        assert_eq!(lib.run_source_now("fdcSrLegacy").await, Ok(5));
        assert_eq!(foods(&env.db).await.len(), 7);
        let sr = source_row(&env.db, "fdcSrLegacy").await;
        assert_eq!((sr.status.as_str(), sr.item_count), ("succeeded", 5));
        assert_eq!(sr.release.as_ref().map(String::len), Some(64));
        assert!(
            !env.images.join("downloads/fdcSrLegacy.zip").exists(),
            "the download is removed once loaded"
        );

        let linked = links(&env.db).await;
        let link = |id: &str| linked.get(id).map(|(fdc, origin)| (*fdc, origin.as_str()));
        assert_eq!(link("onion"), Some((170_000, "auto")), "\"Onions, raw\"");
        assert_eq!(link("yellow-onion"), Some((790_646, "auto")));
        assert_eq!(
            link("garlic"),
            Some((1_104_647, "auto")),
            "Foundation and SR both have \"Garlic, raw\": Foundation wins"
        );
        assert_eq!(
            link("canola-oil"),
            Some((172_336, "auto")),
            "\"Oil, canola\""
        );
        assert_eq!(
            link("salt"),
            None,
            "\"Salt, table\" is table salt, not salt"
        );
        assert_eq!(
            link("white-rice"),
            None,
            "no food answers to \"white rice\""
        );

        // An unchanged release changes nothing.
        let before = source_row(&env.db, "fdcSrLegacy").await.release;
        assert_eq!(lib.run_source_now("fdcSrLegacy").await, Ok(5));
        assert_eq!(source_row(&env.db, "fdcSrLegacy").await.release, before);

        // A new release without two foods: the owner's food is kept as retired, the other goes.
        env.db
            .write(|tx, s| {
                tx.insert(s.ingredient_fdc_map)
                    .values([crate::storage::InsertIngredientFdcMap::new(
                        "salt", 173_468, "owner",
                    )])
                    .execute()?;
                Ok(())
            })
            .await
            .unwrap();
        env.fake.bytes(
            fdc::SR_LEGACY_URL,
            "application/zip",
            &zip(
                "sr_legacy.json",
                &sr_without(&[
                    "Salt, table",
                    "Rice, white, long-grain, regular, raw, unenriched",
                ]),
            ),
        );
        assert_eq!(lib.run_source_now("fdcSrLegacy").await, Ok(3));
        let now = foods(&env.db).await;
        assert!(
            now.contains(&(173_468, true)),
            "owner-linked food retired, not deleted"
        );
        assert!(
            !now.iter().any(|(id, _)| *id == 169_756),
            "unlinked food deleted"
        );
        assert_eq!(
            links(&env.db).await.get("salt").map(|l| l.1.as_str()),
            Some("owner")
        );

        // A retired food comes back when a later release has it again.
        env.fake.bytes(
            fdc::SR_LEGACY_URL,
            "application/zip",
            &zip("sr_legacy.json", SR_LEGACY_JSON),
        );
        assert_eq!(lib.run_source_now("fdcSrLegacy").await, Ok(5));
        assert!(foods(&env.db).await.contains(&(173_468, false)));
    }

    #[tokio::test]
    async fn fdc_load_pauses_when_disabled_and_resumes_without_downloading_again() {
        let env = setup("lib-fdc-resume");
        let mut fdc_config = env.fdc_config();
        fdc_config.batch_size = 2;
        let lib = env.library_with_loaders(LoaderConfig {
            mealdb: fast_mealdb_config("1"),
            myplate_dir: None,
            myplate_wayback: fast_wayback_config(None),
            fdc: fdc_config,
        });
        env.fake.bytes(
            fdc::SR_LEGACY_URL,
            "application/zip",
            &zip("sr_legacy.json", SR_LEGACY_JSON),
        );

        // The source is still disabled, so the run stops after its first batch of two.
        assert_eq!(lib.run_source_now("fdcSrLegacy").await, Ok(2));
        let paused = source_row(&env.db, "fdcSrLegacy").await;
        assert_eq!(
            (paused.status.as_str(), paused.phase.as_deref(), paused.done),
            ("interrupted", Some("foods"), 2)
        );
        assert_eq!(foods(&env.db).await.len(), 2);
        assert!(
            env.images.join("downloads/fdcSrLegacy.zip").exists(),
            "kept for resume"
        );

        enable(&lib, "fdcSrLegacy").await;
        assert_eq!(lib.run_source_now("fdcSrLegacy").await, Ok(5));
        assert_eq!(
            env.fake.calls_for(fdc::SR_LEGACY_URL),
            1,
            "the zip is reused"
        );
        assert_eq!(foods(&env.db).await.len(), 5);
        let done = source_row(&env.db, "fdcSrLegacy").await;
        assert_eq!(
            (done.status.as_str(), done.phase, done.done),
            ("succeeded", None, 0)
        );
        assert!(!env.images.join("downloads/fdcSrLegacy.zip").exists());
    }
}
