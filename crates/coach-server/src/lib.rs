//! The Personal Coach API as a library: `app` builds the whole router. The `coach-server`
//! binary serves it on loopback, and `coach-client`'s tests run it in-process.

use std::{env, error::Error, path::PathBuf, sync::Arc};

use axum::{Router, middleware::from_fn_with_state};

mod auth;
mod awake;
mod body;
mod career;
mod clock;
mod coach;
#[cfg(test)]
mod contract_fixtures;
mod cooking;
mod devices;
mod dinners;
mod eat_now;
mod exercises;
mod foods;
mod glance;
mod goals;
mod health;
mod ingredients;
mod intake;
mod key_file;
mod library;
mod live_timer;
mod media;
mod money;
mod nutrition;
mod pantry;
mod places;
mod plan;
mod preferences;
mod prices;
mod push;
mod recipes;
mod schedule;
mod schema;
mod setup;
mod shopping;
mod storage;
mod supplements;
mod sync;
mod upgrade;
mod vault;
mod voice;

pub type StartError = Box<dyn Error + Send + Sync>;

/// Where the server keeps its data and what it does on its own.
pub struct Options {
    pub db_path: PathBuf,
    pub media_dir: PathBuf,
    /// The secret shared with the web app's server. Needed to pair devices.
    pub internal_token: Option<String>,
    /// Load the recipe library, replay waiting budget writes and send notifications in the
    /// background.
    pub background: bool,
    pub stand_ins: StandIns,
}

/// Services on this computer that stand in for real ones, for trying things out:
/// `http://127.0.0.1:<port>`. Any other address is ignored, and without one only the real, known
/// services are ever sent anything.
#[derive(Default)]
pub struct StandIns {
    /// For the browsers' push services (`COACH_PUSH_STAND_IN`).
    pub push: Option<String>,
    /// For the app that shows the live timer (`COACH_LIVE_TIMER_STAND_IN`).
    pub live_timer: Option<String>,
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
            stand_ins: StandIns {
                push: env::var("COACH_PUSH_STAND_IN").ok(),
                live_timer: env::var("COACH_LIVE_TIMER_STAND_IN").ok(),
            },
        })
    }
}

/// Where the server's answers come from outside its own database and files.
struct Outside<P> {
    money: money::Money,
    foods: Vec<Arc<dyn foods::upstream::ProductSource>>,
    recipe_pages: P,
}

/// Opens (and migrates) the database and builds every route. Unoptimized builds need more
/// than a 1 MiB stack here.
pub async fn app(options: Options) -> Result<Router, StartError> {
    let db = storage::CoachDb::open(&options.db_path)?;
    let outside = Outside {
        money: money::Money::from_env(db.clone(), &options.db_path),
        foods: foods::upstream::from_env(),
        recipe_pages: recipes::HttpFetcher::default(),
    };
    router(options, db, outside).await
}

async fn router(
    options: Options,
    db: storage::CoachDb,
    outside: Outside<impl recipes::PageFetcher>,
) -> Result<Router, StartError> {
    let Options {
        db_path,
        media_dir,
        internal_token,
        background,
        stand_ins,
    } = options;
    let Outside {
        money,
        foods,
        recipe_pages,
    } = outside;
    let exercise_library = exercises::Library::load()?;
    let push = push::Push::new(
        db.clone(),
        db_path.with_file_name("push.key"),
        stand_ins.push,
    );
    let live_timer = live_timer::LiveTimer::new(
        db.clone(),
        vault::KeySource::from_env(&db_path),
        Arc::new(live_timer::PushWard::new(stand_ins.live_timer)),
    );
    let plan_library: Arc<[_]> = exercise_library.exercises().into();
    let coach_exercises = coach::exercise_refs(exercise_library.exercises());
    let access = auth::Access::new(db.clone(), internal_token.as_deref());
    let schedule = Arc::new(schedule::sources(
        db.clone(),
        money.clone(),
        plan_library.clone(),
    ));
    let parser = coach::Coach::new(db.clone(), coach_exercises, schedule.clone());
    places::remember_home(&db)?;
    plan::remember_days(&db)?;
    let foods = foods::Foods::new(db.clone(), foods);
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
    let recipe_routes = recipes::routes(db.clone(), recipe_images, recipe_pages)?;
    let cooking_routes = cooking::routes(db.clone());
    let media_routes = media::routes(db.clone(), media_dir.clone())?;
    if background {
        library.spawn_startup_autoload()?;
        money.spawn_replay();
        push.spawn();
        live_timer.spawn();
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
        .nest(
            auth::GLANCE_PATH,
            glance::routes(db.clone(), plan_library.clone(), schedule.clone()),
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
        .nest("/v1/dinners", dinners::routes(db.clone(), money.clone()))
        .nest("/v1/eat-now", eat_now::routes(db.clone()))
        .nest("/v1/shopping", shopping::routes(db.clone()))
        .nest("/v1/supplements", supplements::routes(db.clone()))
        .nest("/v1/prices", prices::routes(db.clone()))
        .nest("/v1/money", money::routes(money.clone()))
        .nest("/v1/coach", coach::routes(parser.clone()))
        .nest(
            "/v1/voice",
            voice::routes(voice::Voice::from_env(db.clone(), parser)),
        )
        .nest("/v1/ingredients", ingredients::routes(db.clone()))
        .nest("/v1/devices", devices::routes(db.clone(), &access))
        .nest("/v1/notifications", push::routes(push))
        .nest("/v1/live-timer", live_timer::routes(live_timer))
        .nest("/v1/setup", setup::routes(db.clone()))
        .nest("/v1/time-zone", places::routes(db.clone()))
        .nest("/v1/usual-sleep", awake::routes(db.clone()))
        .nest("/v1/goals", goals::routes(db.clone()));
    // Outermost, so they cover every route, including ones added later.
    Ok(routes
        .layer(from_fn_with_state(places::Told::new(db), places::told))
        .layer(from_fn_with_state(access, auth::authenticate)))
}
