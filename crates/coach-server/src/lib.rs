//! The Personal Coach API as a library: `app` builds the whole router. The `coach-server`
//! binary serves it on loopback, and `coach-client`'s tests run it in-process.

use std::{env, error::Error, path::PathBuf};

use axum::{Router, middleware::from_fn_with_state};

mod auth;
mod body;
mod career;
mod coach;
mod cooking;
mod devices;
mod exercises;
mod foods;
mod goals;
mod health;
mod ingredients;
mod library;
mod media;
mod money;
mod nutrition;
mod pantry;
mod plan;
mod preferences;
mod prices;
mod recipes;
mod schedule;
mod schema;
mod storage;
mod sync;
mod voice;

pub type StartError = Box<dyn Error + Send + Sync>;

/// Where the server keeps its data and what it does on its own.
pub struct Options {
    pub db_path: PathBuf,
    pub media_dir: PathBuf,
    /// The secret shared with the web app's server. Needed to pair devices.
    pub internal_token: Option<String>,
    /// Load the recipe library and replay waiting budget writes in the background.
    pub background: bool,
}

impl Options {
    /// Fails on a secret that can't be read, instead of starting without one.
    pub fn from_env() -> Result<Self, StartError> {
        let db_path = env::var_os("COACH_DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(".coach-data/coach.sqlite3"));
        let internal_token = match env::var("COACH_INTERNAL_TOKEN") {
            Ok(token) => Some(token),
            Err(env::VarError::NotPresent) => None,
            Err(env::VarError::NotUnicode(_)) => {
                return Err("COACH_INTERNAL_TOKEN isn't valid text.".into());
            }
        };
        Ok(Self {
            media_dir: env::var_os("COACH_MEDIA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| db_path.with_file_name("media")),
            db_path,
            internal_token,
            background: true,
        })
    }
}

/// Opens (and migrates) the database and builds every route. Unoptimized builds need more
/// than a 1 MiB stack here.
pub async fn app(options: Options) -> Result<Router, StartError> {
    let Options {
        db_path,
        media_dir,
        internal_token,
        background,
    } = options;
    let exercise_library = exercises::Library::load()?;
    let plan_library: std::sync::Arc<[_]> = exercise_library.exercises().into();
    let coach_exercises = coach::exercise_refs(exercise_library.exercises());
    let db = storage::CoachDb::open(&db_path)?;
    let access = auth::Access::new(db.clone(), internal_token.as_deref());
    let money = money::Money::from_env(db.clone(), &db_path);
    let schedule = std::sync::Arc::new(schedule::sources(db.clone(), money.clone()));
    let parser = coach::Coach::new(db.clone(), coach_exercises, schedule.clone());
    career::seed_samples(&db, foods::today()).await?;
    let foods = foods::Foods::new(db.clone(), foods::upstream::from_env());
    let recipe_images = media_dir.join("recipe-images");
    let downloads = db_path.with_file_name("downloads");
    let library = library::Library::new(
        db.clone(),
        recipe_images.clone(),
        downloads,
        // FoodData Central zips are up to ~12 MB; allow slow links.
        recipes::HttpFetcher::with_timeout(std::time::Duration::from_secs(300)),
    )?;
    // Startup setup takes the database synchronously; build every router before the
    // background library load starts using it.
    let recipe_routes =
        recipes::routes(db.clone(), recipe_images, recipes::HttpFetcher::default())?;
    let cooking_routes = cooking::routes(db.clone());
    let media_routes = media::routes(db.clone(), media_dir.clone())?;
    if background {
        library.spawn_startup_autoload()?;
        money.spawn_replay();
    }
    let routes = Router::new()
        .nest(
            "/v1/fitness/exercises",
            exercises::routes(
                exercise_library,
                exercises::ImageCache::new(
                    media_dir.join("exercise-images"),
                    exercises::Upstream::default(),
                ),
            ),
        )
        .nest(
            "/v1/fitness/plan",
            plan::routes(db.clone(), plan_library.clone()),
        )
        .nest("/v1/sync", sync::routes(db.clone(), plan_library))
        .nest("/v1/fitness/summary", plan::summary_routes(db.clone()))
        .nest("/v1/body", body::routes(db.clone()))
        .nest("/v1/health", health::routes(db.clone()))
        .nest("/v1/cooking", cooking_routes)
        .nest("/v1/nutrition", nutrition::routes(db.clone()))
        .nest("/v1/schedule", schedule::routes(schedule))
        .nest("/v1/career", career::routes(db.clone()))
        .nest("/v1/preferences", preferences::routes(db.clone()))
        .nest("/v1/recipes", recipe_routes)
        .nest("/v1/library", library::router(library))
        .nest("/v1/media", media_routes)
        .nest("/v1/foods", foods::routes(foods.clone()))
        .nest("/v1/pantry", pantry::routes(foods))
        .nest("/v1/prices", prices::routes(db.clone()))
        .nest("/v1/money", money::routes(money.clone()))
        .nest("/v1/coach", coach::routes(parser.clone()))
        .nest(
            "/v1/voice",
            voice::routes(voice::Voice::from_env(db.clone(), parser)),
        )
        .nest("/v1/ingredients", ingredients::routes(db.clone()))
        .nest("/v1/devices", devices::routes(db.clone(), &access))
        .nest("/v1/goals", goals::routes(db));
    // Outermost, so it covers every route, including ones added later.
    Ok(routes.layer(from_fn_with_state(access, auth::authenticate)))
}
