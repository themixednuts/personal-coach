//! Every table the server stores, declared once. `build.rs` diffs this file against the last
//! snapshot in `drizzle/` and writes a new migration when it changes; `storage::CoachDb::open`
//! applies them. Timestamps are UTC text: `YYYY-MM-DDTHH:MM:SS.sssZ` unless noted.

use coach_core::{
    body::{HealthReadPrefs, HealthRecordsPrefs, HealthWritePrefs},
    cooking::CookCompleteReceipt,
    food::ProductData,
    goals::Goal,
    nutrition::FoodEntry,
    recipe::DeclaredNutrition,
};
use drizzle::sqlite::prelude::*;

use crate::career::{Contact, Evidence};
use crate::preferences::{Tab, VoicePrefs};

// ---- Fitness ----

/// The training plan (`coach_core::plan`), one versioned document.
#[SQLiteTable(check(name = "training_plan_singleton", expr = "id = 1"))]
pub struct TrainingPlan {
    #[column(primary)]
    pub id: i64,
    #[column(check = "version > 0")]
    pub version: u32,
    #[column(json, check = "json_valid(payload)")]
    pub payload: coach_core::plan::TrainingPlan,
}

/// A pinned workout: the session `coach_core::training::generate` produced when it was
/// started (`workout`, the generated JSON), edited in place, with the context needed to plan
/// swapped-in exercises. At most one is unfinished at a time. One with sets is only ever
/// soft-deleted, and its sets then count nowhere; one without any is really removed.
#[SQLiteTable]
pub struct WorkoutSession {
    #[column(primary)]
    pub id: String,
    #[column(unique)]
    pub request_id: String,
    pub request_body: String,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
    #[column(check = "length(title) BETWEEN 1 AND 200")]
    pub title: String,
    #[column(json, check = "json_valid(workout)")]
    pub workout: serde_json::Value,
    #[column(json, check = "json_valid(context)")]
    pub context: coach_core::training::SessionContext,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub started_at: String,
    pub finished_at: Option<String>,
    pub deleted_at: Option<String>,
    /// When it was logged, for one logged on a later day. When it was done is then only known to
    /// the day, and its times are that day's noon, which no screen shows.
    pub logged_at: Option<String>,
    /// The last sign of the owner that wasn't a set: a tap, or going on after a pause.
    pub touched_at: Option<String>,
    /// The rest going on now. It ends when the owner says so or logs the next set.
    pub rest_started_at: Option<String>,
    /// How long the last rest was suggested to be. It never ends one.
    pub rest_sec: Option<u16>,
}

/// A stretch of a workout that wasn't training. One with nothing done for a while pauses by
/// itself, which is worked out from the last thing done (`plan::running`) and only kept here once
/// the workout goes on.
#[SQLiteTable]
pub struct WorkoutPause {
    #[column(primary, autoincrement)]
    pub id: i64,
    #[column(references = WorkoutSession::id)]
    pub workout_session_id: String,
    pub started_at: String,
    /// Null while it is paused.
    pub ended_at: Option<String>,
    /// `owner`: they paused it. `idle`: it paused by itself. `finished`: it was finished, and
    /// reopened later.
    #[column(check = "reason IN ('owner', 'idle', 'finished')")]
    pub reason: String,
}

#[SQLiteIndex(name = "workout_pause_session")]
pub struct WorkoutPauseSession(WorkoutPause::workout_session_id, WorkoutPause::started_at);

#[SQLiteIndex(name = "workout_session_finished")]
pub struct WorkoutSessionFinished(WorkoutSession::finished_at, WorkoutSession::started_at);

/// What the owner said about a change the plan made (`plan::answers`). `key` names the change
/// (`coach_core::training::aim::Change`), so the same one isn't made again after a no.
#[SQLiteTable(check(
    name = "plan_answer_load",
    expr = "(answer = 'instead') = (load_tenths_lb IS NOT NULL)"
))]
pub struct PlanAnswer {
    #[column(primary, check = "length(key) BETWEEN 1 AND 200")]
    pub key: String,
    #[column(check = "answer IN ('accepted', 'refused', 'instead')")]
    pub answer: String,
    /// The load the owner chose over the one offered.
    #[column(check = "load_tenths_lb BETWEEN 1 AND 15000")]
    pub load_tenths_lb: Option<i32>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub answered_at: String,
}

/// One logged set of a library exercise, and the receipt for its `request_id`. Corrected in
/// place and only soft-deleted. `recorded_at` and `performed_at` use SQLite's `YYYY-MM-DD HH:MM:SS`.
#[SQLiteTable(check(
    name = "training_set_effort",
    expr = "(reps IS NULL) <> (duration_sec IS NULL)"
))]
pub struct TrainingSet {
    #[column(primary, autoincrement)]
    pub id: i64,
    #[column(unique)]
    pub request_id: String,
    pub exercise_id: String,
    #[column(check = "reps BETWEEN 1 AND 1000")]
    pub reps: Option<u16>,
    #[column(check = "duration_sec BETWEEN 1 AND 3600")]
    pub duration_sec: Option<u16>,
    #[column(check = "load_tenths_lb BETWEEN 0 AND 15000")]
    pub load_tenths_lb: Option<u16>,
    /// The owner's own RPE (`coach_core::fitness::parse_set_rpe`); null when they gave none.
    #[column(check = "rpe_tenths BETWEEN 10 AND 100 AND rpe_tenths % 5 = 0")]
    pub rpe_tenths: Option<u8>,
    #[column(default = CURRENT_TIMESTAMP)]
    pub recorded_at: String,
    pub performed_at: Option<String>,
    #[column(references = WorkoutSession::id)]
    pub workout_session_id: Option<String>,
    /// Warm-up sets are kept, but count toward no total.
    #[column(default = "work", check = "kind IN ('work', 'warmup')")]
    pub kind: String,
    /// Which side a one-sided set was for. Null for both at once.
    #[column(check = "side IN ('left', 'right')")]
    pub side: Option<String>,
    /// How the load relates to the lifter's own weight: added (a vest) or taken off (a band or
    /// an assisted machine). Null for an ordinary load.
    #[column(check = "load_mode IN ('added', 'assisted')")]
    pub load_mode: Option<String>,
    /// The load exactly as typed, when it was typed in kilograms. `load_tenths_lb` is the same
    /// load to the nearest tenth of a pound.
    #[column(check = "load_kg_hundredths BETWEEN 0 AND 100000")]
    pub load_kg_hundredths: Option<u32>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
    pub updated_at: Option<String>,
    pub deleted_at: Option<String>,
    /// The time zone it was logged in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "training_set_exercise")]
pub struct TrainingSetExercise(TrainingSet::exercise_id, TrainingSet::id);

#[SQLiteIndex(name = "training_set_session")]
pub struct TrainingSetSession(TrainingSet::workout_session_id, TrainingSet::id);

/// The weekdays the plan had workouts on, from the day it was saved that way until the next row.
/// A day gone by keeps the plan it had. Before the first row nothing is known to be planned.
#[SQLiteTable(without_rowid)]
pub struct PlannedDays {
    #[column(
        primary,
        check = "since GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'"
    )]
    pub since: String,
    #[column(json, check = "json_valid(days)")]
    pub days: std::collections::BTreeSet<coach_core::plan::Weekday>,
}

/// A planned day the owner said no workout happened on.
#[SQLiteTable(without_rowid)]
pub struct WorkoutSkip {
    #[column(
        primary,
        check = "day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'"
    )]
    pub day: String,
    pub said_at: String,
}

// ---- Where the owner is ----

/// Each time the owner's time zone changed (`places`). It only grows, so the zone of a moment
/// gone by never changes.
#[SQLiteTable]
pub struct ZoneChange {
    #[column(primary, autoincrement)]
    pub seq: i64,
    #[column(check = "length(zone) BETWEEN 1 AND 64")]
    pub zone: String,
    /// Null for the first: home, and all the time before.
    pub since: Option<String>,
}

/// When the owner said they usually sleep (`awake`), local time. Both null: the app doesn't go by
/// their sleep at all. No row: Apple Health says it, if anything does.
#[SQLiteTable(
    check(name = "usual_sleep_singleton", expr = "id = 1"),
    check(name = "usual_sleep_both", expr = "(asleep IS NULL) = (awake IS NULL)")
)]
pub struct UsualSleep {
    #[column(primary)]
    pub id: i64,
    #[column(check = "asleep GLOB '[0-2][0-9]:[0-5][0-9]'")]
    pub asleep: Option<String>,
    #[column(check = "awake GLOB '[0-2][0-9]:[0-5][0-9]'")]
    pub awake: Option<String>,
    pub said_at: String,
}

// ---- Goals and food diary ----

#[SQLiteTable(check(name = "personal_goal_singleton", expr = "id = 1"))]
pub struct PersonalGoal {
    #[column(primary)]
    pub id: i64,
    pub version: u32,
    #[column(json)]
    pub payload: Goal,
}

#[SQLiteTable]
pub struct FoodLog {
    #[column(primary, autoincrement)]
    pub id: i64,
    #[column(unique)]
    pub request_id: String,
    /// The day of the diary it is in, as it was where it was logged.
    pub day: String,
    #[column(json)]
    pub payload: FoodEntry,
    /// Null in rows from before it was kept.
    pub logged_at: Option<String>,
    /// The time zone it was logged in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "food_log_diary")]
pub struct FoodLogDiary(FoodLog::day, FoodLog::id);

/// The owner's answer to "was that everything you ate?". Days without a row were never asked.
#[SQLiteTable]
pub struct FoodDay {
    #[column(
        primary,
        check = "day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'"
    )]
    pub day: String,
    pub whole: bool,
    pub answered_at: String,
}

/// What the owner settled on for dinner. A day without a row, or without a kind, is only
/// suggested.
#[SQLiteTable(check(
    name = "dinner_recipe",
    expr = "(kind IS NOT NULL AND kind <> 'out') = (recipe_id IS NOT NULL)"
))]
pub struct Dinner {
    #[column(
        primary,
        check = "day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'"
    )]
    pub day: String,
    #[column(check = "kind IN ('cook', 'leftovers', 'out')")]
    pub kind: Option<String>,
    #[column(references = Recipe::id)]
    pub recipe_id: Option<String>,
    /// Recipes swapped away for that day.
    #[column(json, check = "json_valid(passed)")]
    pub passed: Vec<String>,
    pub updated_at: String,
}

/// Dishes that are never suggested again, until the owner takes one back.
#[SQLiteTable]
pub struct RefusedDish {
    #[column(primary, references = Dish::id)]
    pub dish_id: String,
    pub refused_at: String,
}

// ---- Budget (ynab-rs) ----
//
// The budget itself lives in ynab-rs; nothing here mirrors its ledger (owner, 20:50). These
// tables hold the connection, writes waiting to sync, and grocery review decisions.

/// The one budget connection. Tokens are sealed with XChaCha20-Poly1305 under the owner's key
/// (`vault`) and never leave the server.
#[SQLiteTable(check(name = "budget_connection_singleton", expr = "id = 1"))]
pub struct BudgetConnection {
    #[column(primary)]
    pub id: i64,
    #[column(check = "length(base_url) BETWEEN 8 AND 300")]
    pub base_url: String,
    #[column(check = "length(token_endpoint) BETWEEN 8 AND 400")]
    pub token_endpoint: String,
    #[column(check = "length(client_id) BETWEEN 1 AND 200")]
    pub client_id: String,
    pub scope: String,
    pub access_token_sealed: String,
    pub refresh_token_sealed: String,
    pub access_expires_at: String,
    /// Bumped by every refresh, so concurrent callers refresh once.
    #[column(default = 0)]
    pub token_generation: i64,
    /// ynab-rs refused the refresh token, or the key no longer opens the tokens.
    #[column(default = false)]
    pub reauth_required: bool,
    #[column(check = "length(budget_id) BETWEEN 1 AND 200")]
    pub budget_id: Option<String>,
    /// Who the owner signed in as, in ynab-rs. Idempotency-Keys belong to that user.
    #[column(check = "length(user_id) BETWEEN 1 AND 200")]
    pub user_id: Option<String>,
    /// The owner's grocery categories, for "Log grocery prices".
    #[column(json, check = "json_valid(grocery_category_ids)")]
    pub grocery_category_ids: Vec<String>,
    pub connected_at: String,
    pub updated_at: String,
}

/// A client registered with ynab-rs (dynamic registration), reused for later connects.
#[SQLiteTable(without_rowid)]
pub struct BudgetOauthClient {
    #[column(primary)]
    pub base_url: String,
    #[column(primary)]
    pub redirect_uri: String,
    #[column(check = "length(client_id) BETWEEN 1 AND 200")]
    pub client_id: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
}

/// An authorization in progress (PKCE `S256`), valid for 10 minutes.
#[SQLiteTable(without_rowid)]
pub struct BudgetAuthRequest {
    #[column(primary, check = "length(state) BETWEEN 32 AND 64")]
    pub state: String,
    pub verifier_sealed: String,
    pub base_url: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub scope: String,
    pub expires_at: String,
}

/// Budget writes, in order (owner, 21:15: queue and replay). Each keeps the `Idempotency-Key`
/// and `If-Match` it was prepared with; a replay never refreshes them.
/// `needsDetails`: a cash expense still missing account, payee or category (never guessed), or
/// whose details ynab-rs refused (`problem`). `waiting`: not confirmed by the budget yet.
/// `applied`: ynab-rs accepted it (`receipt`). `review`: ynab-rs refused it on replay
/// (`problem`), for the owner. `rejected`: refused while the owner was submitting it, so the
/// form showed the reason. Rows are only soft-deleted.
#[SQLiteTable]
pub struct BudgetOutbox {
    #[column(primary, autoincrement)]
    pub seq: i64,
    #[column(unique, check = "length(id) BETWEEN 1 AND 64")]
    pub id: String,
    #[column(unique, check = "length(idempotency_key) BETWEEN 8 AND 200")]
    pub idempotency_key: String,
    /// sha256 of method, path, If-Match and body: the same key with another request is refused.
    pub request_hash: String,
    #[column(check = "method IN ('POST', 'PUT', 'PATCH', 'DELETE')")]
    pub method: String,
    /// Below `/api/v1/budgets/{budgetId}/`, still percent-encoded.
    #[column(check = "length(path) BETWEEN 1 AND 600")]
    pub path: String,
    #[column(check = "length(budget_id) BETWEEN 1 AND 200")]
    pub budget_id: Option<String>,
    /// The ynab-rs user it was last sent as: the same key from someone else is a new request.
    #[column(check = "length(user_id) BETWEEN 1 AND 200")]
    pub user_id: Option<String>,
    /// The revision it was prepared against.
    pub if_match: Option<String>,
    /// The revision it was last sent with: a later one when only our own earlier changes came
    /// between. Kept before each send, so a resend is the same request.
    pub sent_if_match: Option<String>,
    /// The JSON body, or `null` when the write has none.
    #[column(json)]
    pub body: serde_json::Value,
    /// The body it was last sent with, when it isn't `body`: the Assigned figure before it, moved
    /// on by our own earlier changes.
    #[column(json)]
    pub sent_body: Option<serde_json::Value>,
    #[column(check = "state IN ('needsDetails', 'waiting', 'applied', 'review', 'rejected')")]
    pub state: String,
    /// A cash expense, completed here: if ynab-rs refuses it, it needs its details again.
    #[column(default = false)]
    pub cash: bool,
    /// It was sent and no answer settled it, so it may already be in the budget. Set before
    /// each send, and cleared once ynab-rs says.
    #[column(default = false)]
    pub outcome_unknown: bool,
    #[column(default = 0)]
    pub attempts: i64,
    pub last_attempt_at: Option<String>,
    /// Why the last attempt didn't reach ynab-rs: `unreachable`, `maintenance`, `reauthRequired`.
    pub last_error: Option<String>,
    pub status_code: Option<i64>,
    /// ynab-rs's error (`{code, message, retryable, details}`) for `review` and `rejected`.
    #[column(json)]
    pub problem: Option<serde_json::Value>,
    #[column(json)]
    pub receipt: Option<serde_json::Value>,
    /// The budget revision it committed (`X-Budget-Revision`). An edited record's own revision is
    /// in `receipt`.
    #[column(check = "budget_revision > 0")]
    pub budget_revision: Option<i64>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    pub applied_at: Option<String>,
    pub deleted_at: Option<String>,
}

#[SQLiteIndex(name = "budget_outbox_state")]
pub struct BudgetOutboxState(BudgetOutbox::state, BudgetOutbox::seq);

/// A grocery outflow the owner chose not to itemise. Itemised ones are the price observations
/// that name the transaction; the rest come live from ynab-rs.
#[SQLiteTable(without_rowid)]
pub struct GrocerySkip {
    #[column(primary, check = "length(transaction_id) BETWEEN 1 AND 200")]
    pub transaction_id: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub skipped_at: String,
}

// ---- Progress media ----

/// Files live under the media directory at `<first 2 hex>/<sha256>.<ext>`; rows are only
/// ever soft-deleted.
#[SQLiteTable]
pub struct ProgressMedia {
    #[column(primary)]
    pub id: String,
    #[column(unique)]
    pub request_id: String,
    #[column(check = "kind IN ('photo', 'clip')")]
    pub kind: String,
    #[column(check = "length(sha256) = 64")]
    pub sha256: String,
    pub mime: String,
    #[column(check = "bytes > 0")]
    pub bytes: i64,
    #[column(check = "taken_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'")]
    pub taken_on: Option<String>,
    #[column(check = "length(label) BETWEEN 1 AND 120")]
    pub label: Option<String>,
    #[column(check = "duration_ms >= 0")]
    pub duration_ms: Option<i64>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    pub deleted_at: Option<String>,
    /// The time zone it was added in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "progress_media_list")]
pub struct ProgressMediaList(ProgressMedia::kind, ProgressMedia::created_at);

#[SQLiteIndex(name = "progress_media_content")]
pub struct ProgressMediaContent(ProgressMedia::sha256);

// ---- Foods and pantry ----

/// Packaged food products: the barcode lookup cache (USDA FoodData Central, Open Food Facts)
/// and products the owner entered. Open Food Facts rows are ODbL data: keep them in this
/// database, not in the repository.
#[SQLiteTable(check(
    name = "food_product_owner_request",
    expr = "(source = 'user') = (request_id IS NOT NULL)"
))]
pub struct FoodProduct {
    #[column(primary)]
    pub id: String,
    #[column(unique, check = "length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*'")]
    pub gtin: Option<String>,
    #[column(unique)]
    pub request_id: Option<String>,
    #[column(check = "source IN ('usda', 'openFoodFacts', 'user')")]
    pub source: String,
    pub name: Option<String>,
    #[column(json)]
    pub payload: ProductData,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub fetched_at: String,
}

/// Barcodes no upstream source knew. Rechecked once `checked_at` is a week old.
#[SQLiteTable(without_rowid)]
pub struct FoodBarcodeMiss {
    #[column(primary, check = "length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*'")]
    pub gtin: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub checked_at: String,
}

/// Pantry inventory: each row is one batch, with its own dates and place. Quantities are
/// thousandths of `unit`. Every change is also a `PantryEvent`. Rows are only soft-deleted.
#[SQLiteTable(check(
    name = "pantry_item_each",
    expr = "(each_milli IS NULL) = (each_unit IS NULL)"
))]
pub struct PantryItem {
    #[column(primary)]
    pub id: String,
    #[column(unique)]
    pub request_id: String,
    pub request_body: String,
    #[column(references = FoodProduct::id)]
    pub product_id: Option<String>,
    #[column(check = "length(gtin) = 14 AND gtin NOT GLOB '*[^0-9]*'")]
    pub gtin: Option<String>,
    #[column(check = "length(name) BETWEEN 1 AND 120")]
    pub name: String,
    /// Null when the owner has some but not how much. Never the same as 0, which is "ran out".
    #[column(check = "quantity_milli >= 0")]
    pub quantity_milli: Option<i64>,
    #[column(check = "length(unit) BETWEEN 1 AND 24")]
    pub unit: String,
    #[column(check = "location IN ('pantry', 'fridge', 'freezer')")]
    pub location: String,
    /// Only what the owner entered or the barcode carried, never an estimate.
    #[column(check = "expires_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'")]
    pub expires_on: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub added_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
    /// The amount is about right: a rough count, or one worked out with an estimated weight.
    #[column(default = false)]
    pub approximate: bool,
    #[column(check = "opened_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'")]
    pub opened_on: Option<String>,
    /// What one `unit` of this batch holds ("1 can is 400 g"), as the owner entered it.
    #[column(check = "each_milli > 0")]
    pub each_milli: Option<i64>,
    #[column(check = "length(each_unit) BETWEEN 1 AND 24")]
    pub each_unit: Option<String>,
    /// Leftovers: the cook they came from.
    #[column(references = Cook::id)]
    pub cook_id: Option<String>,
    /// The time zone it was added in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "pantry_item_list")]
pub struct PantryItemList(PantryItem::location, PantryItem::expires_on);

#[SQLiteIndex(name = "pantry_item_gtin")]
pub struct PantryItemGtin(PantryItem::gtin);

/// The pantry's ledger: one row per change to a batch. Rows never change; undoing one adds
/// another that names it. `request_id` makes retries safe.
#[SQLiteTable(check(
    name = "pantry_event_undone",
    expr = "(kind = 'undone') = (undoes IS NOT NULL)"
))]
pub struct PantryEvent {
    #[column(primary, autoincrement)]
    pub seq: i64,
    #[column(unique, check = "length(request_id) BETWEEN 1 AND 200")]
    pub request_id: String,
    #[column(references = PantryItem::id)]
    pub item_id: String,
    #[column(
        check = "kind IN ('added', 'used', 'cooked', 'counted', 'checked', 'threwOut', 'moved', 'opened', 'edited', 'removed', 'restored', 'undone')"
    )]
    pub kind: String,
    /// The amount as it was asked for: 1 cup, of a batch kept in grams.
    #[column(check = "amount_milli > 0")]
    pub amount_milli: Option<i64>,
    pub amount_unit: Option<String>,
    /// The batch's unit at the time, for the three amounts below.
    pub unit: String,
    /// What it added to or took from the batch. Null when either amount wasn't known.
    pub change_milli: Option<i64>,
    /// Null when not known, and in rows from before the ledger kept them.
    #[column(check = "before_milli >= 0")]
    pub before_milli: Option<i64>,
    #[column(check = "after_milli >= 0")]
    pub after_milli: Option<i64>,
    /// The change was worked out with an estimated weight.
    #[column(default = false)]
    pub approximate: bool,
    /// How the asked amount became the batch's unit, when that took more than arithmetic
    /// ("1 clove is about 3 g (USDA)").
    pub basis: Option<String>,
    /// What the batch looked like before, for undo. Null in rows from before the ledger kept it.
    #[column(json, check = "json_valid(before)")]
    pub before: Option<coach_core::kitchen::Snapshot>,
    #[column(references = Cook::id)]
    pub cook_id: Option<String>,
    #[column(unique, references = PantryEvent::seq)]
    pub undoes: Option<i64>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    /// The time zone it was made in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "pantry_event_item")]
pub struct PantryEventItem(PantryEvent::item_id, PantryEvent::seq);

#[SQLiteIndex(name = "pantry_event_cook")]
pub struct PantryEventCook(PantryEvent::cook_id);

// ---- Shakes and supplements ----

/// A shake or supplement the owner takes (`coach_core::supplements`), as one serving. Rows are
/// only soft-deleted.
#[SQLiteTable]
pub struct Supplement {
    #[column(primary)]
    pub id: String,
    #[column(unique, check = "length(request_id) BETWEEN 8 AND 64")]
    pub request_id: String,
    #[column(json, check = "json_valid(payload)")]
    pub payload: coach_core::supplements::Supplement,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

/// Each time one was taken. A shake's entry in the diary is `shake:<id>`.
#[SQLiteTable]
pub struct SupplementTaken {
    /// The request that logged it, so a retry logs nothing twice.
    #[column(primary, check = "length(id) BETWEEN 8 AND 64")]
    pub id: String,
    #[column(references = Supplement::id)]
    pub supplement_id: String,
    #[column(check = "servings_milli > 0")]
    pub servings_milli: i64,
    /// One serving as it was then.
    #[column(json, check = "json_valid(was)")]
    pub was: coach_core::supplements::Supplement,
    pub taken_at: String,
    /// The time zone it was logged in (IANA).
    pub zone: Option<String>,
    pub undone_at: Option<String>,
}

#[SQLiteIndex(name = "supplement_taken_when")]
pub struct SupplementTakenWhen(SupplementTaken::supplement_id, SupplementTaken::taken_at);

// ---- Shopping ----

/// The shopping list. A line is open until it is ticked or removed. Rows are only soft-deleted.
#[SQLiteTable(check(
    name = "shopping_item_amount",
    expr = "(quantity_milli IS NULL) = (unit IS NULL)"
))]
pub struct ShoppingItem {
    #[column(primary)]
    pub id: String,
    #[column(unique, check = "length(request_id) BETWEEN 8 AND 200")]
    pub request_id: String,
    #[column(check = "length(name) BETWEEN 1 AND 120")]
    pub name: String,
    /// The food it is (`suggest::match_key`, else the name), to put lines for one food together.
    pub key: String,
    /// Null when the line doesn't say how much.
    #[column(check = "quantity_milli > 0")]
    pub quantity_milli: Option<i64>,
    #[column(check = "length(unit) BETWEEN 1 AND 24")]
    pub unit: Option<String>,
    #[column(check = "reason IN ('recipe', 'ranOut', 'manual')")]
    pub reason: String,
    #[column(references = Recipe::id)]
    pub recipe_id: Option<String>,
    /// The recipes planned for the days ahead that need it. `recipe_id` is null then. Null in rows
    /// from before dinners were planned.
    #[column(json)]
    pub recipes: Option<Vec<String>>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub ticked_at: Option<String>,
    /// The batch it became, when ticking it put it in the kitchen.
    #[column(references = PantryItem::id)]
    pub item_id: Option<String>,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

/// Adding a recipe's missing ingredients twice doesn't double them.
#[SQLiteIndex(
    unique,
    name = "shopping_item_recipe",
    where = "recipe_id IS NOT NULL AND ticked_at IS NULL AND deleted_at IS NULL"
)]
pub struct ShoppingItemRecipe(ShoppingItem::recipe_id, ShoppingItem::key);

// ---- Career and preferences ----

/// Job leads. The next step is split into columns so the schedule and summary can filter on
/// its due date. Sample leads carry no request.
#[SQLiteTable(
    check(
        name = "career_lead_next_step",
        expr = "(next_text IS NULL) = (next_due_on IS NULL)"
    ),
    check(
        name = "career_lead_next_time",
        expr = "next_time IS NULL OR next_due_on IS NOT NULL"
    ),
    check(
        name = "career_lead_request",
        expr = "(request_id IS NULL) = (request_body IS NULL) AND (request_id IS NOT NULL OR sample = 1)"
    )
)]
pub struct CareerLead {
    #[column(primary)]
    pub id: String,
    #[column(unique)]
    pub request_id: Option<String>,
    pub request_body: Option<String>,
    #[column(check = "length(company) BETWEEN 1 AND 120")]
    pub company: String,
    #[column(check = "length(role) BETWEEN 1 AND 160")]
    pub role: String,
    #[column(default = "", check = "length(location) <= 120")]
    pub location: String,
    #[column(check = "length(comp) BETWEEN 1 AND 120")]
    pub comp: Option<String>,
    #[column(check = "stage IN ('sourced', 'applied', 'screen', 'interview', 'offer', 'closed')")]
    pub stage: String,
    #[column(json)]
    pub contact: Option<Contact>,
    #[column(check = "length(fit) BETWEEN 1 AND 2000")]
    pub fit: Option<String>,
    #[column(json)]
    pub evidence: Vec<Evidence>,
    #[column(check = "length(next_text) BETWEEN 1 AND 300")]
    pub next_text: Option<String>,
    #[column(check = "next_due_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'")]
    pub next_due_on: Option<String>,
    #[column(check = "next_time GLOB '[0-2][0-9]:[0-5][0-9]'")]
    pub next_time: Option<String>,
    /// The time zone `next_time` was written in: a call at 14:00 in Chicago is at 20:00 in Lisbon.
    /// Null without a time, and in rows from before zones were kept, which were written at home.
    pub next_zone: Option<String>,
    #[column(default = false)]
    pub sample: bool,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

#[SQLiteIndex(name = "career_lead_due")]
pub struct CareerLeadDue(CareerLead::next_due_on);

/// A lead's activity log. Append-only; `request_id` makes retries safe.
#[SQLiteTable]
pub struct CareerLog {
    #[column(primary, autoincrement)]
    pub id: i64,
    #[column(references = CareerLead::id)]
    pub lead_id: String,
    #[column(unique)]
    pub request_id: Option<String>,
    pub at: String,
    #[column(check = "length(text) BETWEEN 1 AND 1000")]
    pub text: String,
    /// The time zone it was logged in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "career_log_lead")]
pub struct CareerLogLead(CareerLog::lead_id, CareerLog::at);

/// The owner's app preferences, as one versioned row.
#[SQLiteTable(check(name = "app_preferences_singleton", expr = "id = 1"))]
pub struct AppPreferences {
    #[column(primary)]
    pub id: i64,
    #[column(check = "version >= 1")]
    pub version: u32,
    #[column(json)]
    pub tab_order: Vec<Tab>,
    #[column(json)]
    pub pantry_staples: Vec<String>,
    #[column(json)]
    pub voice: VoicePrefs,
}

/// What the plan and the goals can't say about a setup question (`coach_core::setup`).
#[SQLiteTable]
pub struct SetupMark {
    #[column(primary, check = "length(question) BETWEEN 1 AND 80")]
    pub question: String,
    #[column(check = "mark IN ('answered', 'skipped', 'dismissed')")]
    pub mark: String,
    pub marked_at: String,
}

// ---- Ingredients, USDA FoodData Central and prices paid ----

/// The coach's ingredient vocabulary, shared by recipe lines and price observations: one row
/// per space-folded match key (`coach_core::suggest::match_key`), so "Egg Plants" and
/// "eggplant" are one ingredient and "yellow onion" and "onion" are two.
#[SQLiteTable]
pub struct CanonicalIngredient {
    /// `name_key` with spaces as hyphens ("chicken-thigh").
    #[column(
        primary,
        check = "length(id) BETWEEN 1 AND 200 AND id NOT GLOB '*[^a-z0-9-]*'"
    )]
    pub id: String,
    /// The match key as first seen ("chicken thigh"), shown as the name.
    #[column(check = "length(name_key) BETWEEN 1 AND 200")]
    pub name_key: String,
    #[column(unique, check = "length(compact_key) BETWEEN 1 AND 200")]
    pub compact_key: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
}

/// USDA FoodData Central foods (Foundation Foods and SR Legacy, CC0 1.0), loaded at runtime
/// by `library::fdc`. Values are per 100 g of the food as described.
#[SQLiteTable]
pub struct FdcFood {
    #[column(primary)]
    pub fdc_id: i64,
    #[column(
        references = DataSource::id,
        check = "source_id IN ('fdcFoundation', 'fdcSrLegacy')"
    )]
    pub source_id: String,
    #[column(check = "length(description) BETWEEN 1 AND 400")]
    pub description: String,
    #[column(check = "length(category) BETWEEN 1 AND 200")]
    pub category: Option<String>,
    /// `coach_core::fdc::description_keys`: the whole description and its first segment.
    pub name_key: String,
    pub head_key: String,
    #[column(json)]
    pub qualifiers: Vec<String>,
    /// No longer in the loaded release, but still linked or rejected by the owner.
    #[column(default = false)]
    pub retired: bool,
}

#[SQLiteIndex(name = "fdc_food_description")]
pub struct FdcFoodDescription(FdcFood::description);

/// The space-folded keys each food answers to (`DescriptionKeys::match_keys`), derived at
/// load so ingredient matching is an indexed lookup.
#[SQLiteTable(without_rowid)]
pub struct FdcFoodKey {
    #[column(primary, check = "length(key) BETWEEN 1 AND 400")]
    pub key: String,
    #[column(primary, references = FdcFood::fdc_id, on_delete = CASCADE)]
    pub fdc_id: i64,
}

#[SQLiteIndex(name = "fdc_food_key_food")]
pub struct FdcFoodKeyFood(FdcFoodKey::fdc_id);

/// Only the nutrients the coach reads (`coach_core::fdc::NUTRIENT_IDS`), per 100 g, in the
/// nutrient's own unit.
#[SQLiteTable(without_rowid)]
pub struct FdcNutrient {
    #[column(primary, references = FdcFood::fdc_id, on_delete = CASCADE)]
    pub fdc_id: i64,
    #[column(
        primary,
        check = "nutrient_id IN (1003, 1004, 1005, 1008, 1050, 1063, 1079, 1093, 1258, 2000, 2033, 2047, 2048)"
    )]
    pub nutrient_id: u16,
    #[column(check = "amount >= 0")]
    pub amount: f64,
}

/// Household measures with gram weights. `unit`, `descriptor` and `kind` are read at load by
/// `coach_core::fdc::portion_measure`.
#[SQLiteTable]
pub struct FdcPortion {
    /// FDC's own portion id.
    #[column(primary)]
    pub id: i64,
    #[column(references = FdcFood::fdc_id, on_delete = CASCADE)]
    pub fdc_id: i64,
    #[column(default = 0)]
    pub sequence: i64,
    #[column(check = "amount > 0")]
    pub amount: f64,
    /// FDC `measureUnit.name` ("undetermined" on every SR Legacy row).
    pub measure_unit: String,
    pub modifier: Option<String>,
    #[column(check = "gram_weight > 0")]
    pub gram_weight: f64,
    pub unit: Option<String>,
    pub descriptor: Option<String>,
    #[column(check = "kind IN ('mass', 'volume', 'count', 'reference')")]
    pub kind: String,
}

#[SQLiteIndex(name = "fdc_portion_food")]
pub struct FdcPortionFood(FdcPortion::fdc_id);

/// The FDC food that gives an ingredient its nutrients. `auto` rows come from the matching
/// rule (exactly one qualifying food) and are recomputed after every FDC load; `owner` rows
/// are the owner's choice and are never recomputed. No row: the ingredient is unlinked.
#[SQLiteTable(without_rowid)]
pub struct IngredientFdcMap {
    #[column(
        primary,
        references = CanonicalIngredient::id,
        on_delete = CASCADE
    )]
    pub canonical_ingredient_id: String,
    #[column(references = FdcFood::fdc_id)]
    pub fdc_id: i64,
    #[column(check = "origin IN ('auto', 'owner')")]
    pub origin: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub decided_at: String,
}

#[SQLiteIndex(name = "ingredient_fdc_map_food")]
pub struct IngredientFdcMapFood(IngredientFdcMap::fdc_id);

/// "This USDA food is not this ingredient": the food is never linked automatically again
/// and isn't offered as a candidate.
#[SQLiteTable(without_rowid)]
pub struct IngredientFdcRejection {
    #[column(
        primary,
        references = CanonicalIngredient::id,
        on_delete = CASCADE
    )]
    pub canonical_ingredient_id: String,
    #[column(primary, references = FdcFood::fdc_id)]
    pub fdc_id: i64,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub decided_at: String,
}

#[SQLiteIndex(name = "ingredient_fdc_rejection_food")]
pub struct IngredientFdcRejectionFood(IngredientFdcRejection::fdc_id);

/// A price the owner actually paid; never derived or estimated. `pantryAdd` came with a
/// pantry add, `pantryItem` was added to an item afterwards, and `groceryTransaction` comes
/// from a budget grocery outflow the owner itemised in "Log grocery prices" (package sizes
/// entered by the owner). Rows are only soft-deleted; deleting the pantry item keeps them.
#[SQLiteTable(check(
    name = "price_observation_origin",
    expr = "(origin = 'groceryTransaction') = (source_transaction_id IS NOT NULL) AND (origin = 'groceryTransaction') = (pantry_item_id IS NULL)"
))]
pub struct PriceObservation {
    #[column(primary, check = "length(id) BETWEEN 1 AND 64")]
    pub id: String,
    #[column(unique, check = "length(request_id) BETWEEN 8 AND 64")]
    pub request_id: String,
    pub request_body: String,
    #[column(references = PantryItem::id)]
    pub pantry_item_id: Option<String>,
    /// The budget (ynab-rs) transaction the price was itemised from.
    #[column(check = "length(source_transaction_id) BETWEEN 1 AND 200")]
    pub source_transaction_id: Option<String>,
    /// Follows the item when its name (and so its ingredient) changes.
    #[column(references = CanonicalIngredient::id)]
    pub canonical_ingredient_id: String,
    #[column(check = "observed_on GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'")]
    pub observed_on: String,
    #[column(check = "price_cents BETWEEN 1 AND 10000000")]
    pub price_cents: i64,
    /// What the price bought: 2 lb, 946 ml, 12 each (thousandths of `package_unit`).
    #[column(check = "package_milli > 0")]
    pub package_milli: i64,
    #[column(check = "length(package_unit) BETWEEN 1 AND 24")]
    pub package_unit: String,
    #[column(check = "origin IN ('pantryAdd', 'pantryItem', 'groceryTransaction')")]
    pub origin: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    pub deleted_at: Option<String>,
}

#[SQLiteIndex(name = "price_observation_ingredient")]
pub struct PriceObservationIngredient(
    PriceObservation::canonical_ingredient_id,
    PriceObservation::observed_on,
);

/// One price per pantry item. Deleted ones don't count, so a mistake can be replaced.
#[SQLiteIndex(unique, name = "price_observation_item", where = "deleted_at IS NULL")]
pub struct PriceObservationItem(PriceObservation::pantry_item_id);

// ---- Recipes: normalized Dish -> Variations (Recipe) -> Sources & Ingredients/Steps ----

/// The grouped dish concept (e.g. "Pollo guisado"). Holds one or more concrete variations in
/// `recipe`. Unique on `(name_key, disambiguator)` so genuinely distinct or provisional dishes
/// awaiting owner merge review never silently collide.
#[SQLiteTable]
pub struct Dish {
    #[column(primary, check = "length(id) BETWEEN 1 AND 120")]
    pub id: String,
    #[column(check = "length(name) BETWEEN 1 AND 200")]
    pub name: String,
    #[column(check = "length(name_key) BETWEEN 1 AND 200")]
    pub name_key: String,
    /// Empty string for the primary dish with this `name_key`; deterministic disambiguator
    /// (typically the dish id) when two distinct or provisional dishes share `name_key`.
    #[column(default = "", check = "length(disambiguator) <= 80")]
    pub disambiguator: String,
    #[column(
        check = "cuisine IN ('dominican', 'mexican', 'italian', 'chinese', 'japanese', 'korean', 'indian', 'thai', 'vietnamese', 'mediterranean', 'middleEastern', 'american', 'french', 'caribbean')"
    )]
    pub cuisine: Option<String>,
    #[column(
        check = "primary_course IN ('main', 'side', 'dessert', 'breakfast', 'snack', 'drink', 'other')"
    )]
    pub primary_course: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

#[SQLiteIndex(unique, name = "dish_name_key_unique")]
pub struct DishNameKeyUnique(Dish::name_key, Dish::disambiguator);

#[SQLiteIndex(name = "dish_browse")]
pub struct DishBrowse(Dish::deleted_at, Dish::primary_course, Dish::cuisine);

/// Alternate normalized dish names that resolve to a canonical `Dish` (populated on owner
/// merge accept or explicit alias).
#[SQLiteTable(name = "dish_alias", without_rowid)]
pub struct DishNameAlias {
    #[column(primary, check = "length(key) BETWEEN 1 AND 200")]
    pub key: String,
    #[column(references = Dish::id, on_delete = CASCADE)]
    pub dish_id: String,
    #[column(check = "origin IN ('merge', 'owner')")]
    pub origin: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
}

#[SQLiteIndex(name = "dish_alias_dish")]
pub struct DishAliasDish(DishNameAlias::dish_id);

/// Uncertain dish-grouping candidates recorded for owner review instead of silent merging.
/// Enforces canonical pair ordering (`dish_a_id < dish_b_id`) and uniqueness per pair so a
/// rejected merge is remembered permanently and never re-suggested.
#[SQLiteTable(
    check(name = "dish_merge_order", expr = "dish_a_id < dish_b_id"),
    check(
        name = "dish_merge_decided",
        expr = "(status = 'pending') = (decided_at IS NULL)"
    )
)]
pub struct DishMergeDecision {
    #[column(primary, check = "length(id) BETWEEN 1 AND 120")]
    pub id: String,
    #[column(references = Dish::id, on_delete = CASCADE)]
    pub dish_a_id: String,
    #[column(references = Dish::id, on_delete = CASCADE)]
    pub dish_b_id: String,
    #[column(
        default = "pending",
        check = "status IN ('pending', 'accepted', 'rejected')"
    )]
    pub status: String,
    #[column(check = "length(reason) BETWEEN 1 AND 300")]
    pub reason: String,
    #[column(check = "shared_core_count >= 0")]
    pub shared_core_count: i64,
    #[column(check = "total_core_count >= 0")]
    pub total_core_count: i64,
    #[column(default = false)]
    pub name_match: bool,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    pub decided_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

#[SQLiteIndex(unique, name = "dish_merge_pair")]
pub struct DishMergePair(DishMergeDecision::dish_a_id, DishMergeDecision::dish_b_id);

#[SQLiteIndex(name = "dish_merge_status")]
pub struct DishMergeStatus(DishMergeDecision::status, DishMergeDecision::created_at);

/// One concrete recipe variation belonging to a `Dish`.
/// `content_fingerprint` is UNIQUE: exact cross-source duplicates reuse this row and add a
/// new `recipe_source` link rather than copying recipe data. Variations with different
/// ingredient amounts, units, preparation notes, yield, or ordered steps always get distinct
/// rows (often grouped under the same `dish_id`). Rows are only soft-deleted.
#[SQLiteTable]
pub struct Recipe {
    #[column(primary, check = "length(id) BETWEEN 1 AND 120")]
    pub id: String,
    #[column(references = Dish::id)]
    pub dish_id: String,
    /// Set for owner-created variations forked from an existing variation.
    #[column(references = Recipe::id)]
    pub derived_from_recipe_id: Option<String>,
    /// Short variation label shown in the switcher (e.g. "Serious Eats", "My way", "Spicier").
    #[column(check = "length(label) BETWEEN 1 AND 120")]
    pub label: Option<String>,
    #[column(check = "length(name) BETWEEN 1 AND 200")]
    pub name: String,
    #[column(check = "length(description) BETWEEN 1 AND 2000")]
    pub description: Option<String>,
    pub image_source_url: Option<String>,
    /// A file name inside `<media dir>/recipe-images/`.
    #[column(check = "image_path NOT LIKE '%/%' AND image_path NOT LIKE '%\\%'")]
    pub image_path: Option<String>,
    pub video_url: Option<String>,
    /// Servings stated by the source.
    #[column(check = "servings BETWEEN 1 AND 1000")]
    pub servings: Option<u32>,
    /// Servings set by the owner (wins over `servings`; survives refreshes).
    #[column(check = "servings_owner BETWEEN 1 AND 1000")]
    pub servings_owner: Option<u32>,
    #[column(check = "length(yield_text) BETWEEN 1 AND 120")]
    pub yield_text: Option<String>,
    #[column(check = "length(serving_size) BETWEEN 1 AND 120")]
    pub serving_size: Option<String>,
    #[column(check = "total_minutes >= 0")]
    pub total_minutes: Option<u32>,
    #[column(check = "prep_minutes >= 0")]
    pub prep_minutes: Option<u32>,
    #[column(check = "cook_minutes >= 0")]
    pub cook_minutes: Option<u32>,
    #[column(check = "length(category) BETWEEN 1 AND 60")]
    pub category: Option<String>,
    #[column(
        check = "course IN ('main', 'side', 'dessert', 'breakfast', 'snack', 'drink', 'other')"
    )]
    pub course: Option<String>,
    /// Country or free-text cuisine as the source wrote it ("Poland", "Cajun").
    #[column(check = "length(area) BETWEEN 1 AND 60")]
    pub area: Option<String>,
    /// One of `coach_core::goals::CUISINES`, or null.
    #[column(
        check = "cuisine IN ('dominican', 'mexican', 'italian', 'chinese', 'japanese', 'korean', 'indian', 'thai', 'vietnamese', 'mediterranean', 'middleEastern', 'american', 'french', 'caribbean')"
    )]
    pub cuisine: Option<String>,
    #[column(json)]
    pub tags: Vec<String>,
    /// Declared by the page or USDA MyPlate, per serving; never computed here.
    #[column(json)]
    pub declared_nutrition: Option<DeclaredNutrition>,
    /// Folded name, label, area, category and tags, space-joined, for search.
    pub search_text: String,
    /// SHA-256 hex over normalized ingredients (amount, unit, item, preparation note, usage),
    /// yield/servings, and ordered steps. Enforces exact-content deduplication.
    #[column(unique, check = "length(content_fingerprint) = 64")]
    pub content_fingerprint: String,
    #[column(default = false)]
    pub private: bool,
    #[column(default = false)]
    pub sample: bool,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

#[SQLiteIndex(name = "recipe_list")]
pub struct RecipeList(Recipe::deleted_at, Recipe::created_at);

#[SQLiteIndex(name = "recipe_dish")]
pub struct RecipeDish(Recipe::dish_id, Recipe::deleted_at);

#[SQLiteIndex(name = "recipe_browse")]
pub struct RecipeBrowse(Recipe::deleted_at, Recipe::course, Recipe::cuisine);

/// Provenance linking a source record (catalog item, imported URL, library item, or owner
/// tweak) to one concrete variation (`recipe`). Multiple origins publishing the exact same
/// recipe point to the same `recipe_id` without copying ingredients or steps.
#[SQLiteTable]
pub struct RecipeSource {
    #[column(primary, check = "length(id) BETWEEN 1 AND 120")]
    pub id: String,
    #[column(references = Recipe::id, on_delete = CASCADE)]
    pub recipe_id: String,
    #[column(check = "source_id IN ('coach', 'import', 'owner', 'themealdb', 'myplate')")]
    pub source_id: String,
    #[column(check = "length(source_key) BETWEEN 1 AND 200")]
    pub source_key: String,
    #[column(unique)]
    pub canonical_url: Option<String>,
    pub raw_url: Option<String>,
    #[column(check = "length(source_name) BETWEEN 1 AND 200")]
    pub source_name: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
}

#[SQLiteIndex(unique, name = "recipe_source_key")]
pub struct RecipeSourceKey(RecipeSource::source_id, RecipeSource::source_key);

#[SQLiteIndex(name = "recipe_source_recipe")]
pub struct RecipeSourceRecipe(RecipeSource::recipe_id, RecipeSource::created_at);

/// Idempotency receipts for `POST /v1/recipes/import` and `POST /v1/recipes/{id}/variations`.
/// Stored separately from `recipe` (3NF) because repeat URLs and cross-source exact matches
/// legitimately resolve to an existing variation.
#[SQLiteTable(without_rowid)]
pub struct RecipeImportReceipt {
    #[column(primary, check = "length(request_id) BETWEEN 8 AND 64")]
    pub request_id: String,
    pub request_body: String,
    #[column(references = Recipe::id, on_delete = CASCADE)]
    pub recipe_id: String,
    #[column(check = "outcome IN ('created', 'existingSource', 'matchedContent')")]
    pub outcome: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
}

/// One ingredient line of a variation as written plus its parsed structure.
#[SQLiteTable(check(
    name = "recipe_ingredient_range",
    expr = "quantity_max_milli IS NULL OR (quantity_milli IS NOT NULL AND quantity_max_milli > quantity_milli)"
))]
pub struct RecipeIngredient {
    #[column(primary, autoincrement)]
    pub id: i64,
    #[column(references = Recipe::id, on_delete = CASCADE)]
    pub recipe_id: String,
    #[column(check = "position BETWEEN 0 AND 199")]
    pub position: u16,
    #[column(check = "length(section) BETWEEN 1 AND 120")]
    pub section: Option<String>,
    #[column(check = "length(line) BETWEEN 1 AND 500")]
    pub line: String,
    #[column(check = "quantity_milli >= 0")]
    pub quantity_milli: Option<i64>,
    pub quantity_max_milli: Option<i64>,
    #[column(check = "length(unit) BETWEEN 1 AND 24")]
    pub unit: Option<String>,
    #[column(check = "length(item) BETWEEN 1 AND 200")]
    pub item: Option<String>,
    #[column(check = "length(note) BETWEEN 1 AND 300")]
    pub note: Option<String>,
    #[column(
        default = "needed",
        check = "usage IN ('needed', 'toTaste', 'optional', 'garnish')"
    )]
    pub usage: String,
    pub name_key: Option<String>,
    pub guide_key: Option<String>,
    /// The line's ingredient, by its match key (`suggest::match_key`); null when the line
    /// has no key.
    #[column(references = CanonicalIngredient::id)]
    pub canonical_ingredient_id: Option<String>,
}

#[SQLiteIndex(name = "recipe_ingredient_canonical")]
pub struct RecipeIngredientCanonical(RecipeIngredient::canonical_ingredient_id);

#[SQLiteIndex(unique, name = "recipe_ingredient_position")]
pub struct RecipeIngredientPosition(RecipeIngredient::recipe_id, RecipeIngredient::position);

#[SQLiteIndex(name = "recipe_ingredient_key")]
pub struct RecipeIngredientKey(RecipeIngredient::name_key);

/// Ordered steps of a variation.
#[SQLiteTable(without_rowid)]
pub struct RecipeStep {
    #[column(primary, references = Recipe::id, on_delete = CASCADE)]
    pub recipe_id: String,
    #[column(primary, check = "position BETWEEN 0 AND 199")]
    pub position: u16,
    #[column(check = "length(text) BETWEEN 1 AND 4000")]
    pub text: String,
    #[column(check = "length(section) BETWEEN 1 AND 120")]
    pub section: Option<String>,
    #[column(check = "minutes BETWEEN 1 AND 86400")]
    pub minutes: Option<u32>,
    #[column(check = "length(cue) BETWEEN 1 AND 500")]
    pub cue: Option<String>,
}

/// Library source catalog and refresh progress. Persisted so status survives restarts.
#[SQLiteTable(check(
    name = "data_source_progress",
    expr = "done >= 0 AND (total IS NULL OR total >= 0)"
))]
pub struct DataSource {
    #[column(
        primary,
        check = "id IN ('coach', 'import', 'owner', 'themealdb', 'myplate', 'fdcFoundation', 'fdcSrLegacy')"
    )]
    pub id: String,
    #[column(check = "kind IN ('recipes', 'foods')")]
    pub kind: String,
    #[column(check = "length(name) BETWEEN 1 AND 80")]
    pub name: String,
    #[column(check = "length(credit) BETWEEN 1 AND 300")]
    pub credit: String,
    pub credit_url: Option<String>,
    #[column(check = "length(license) BETWEEN 1 AND 120")]
    pub license: String,
    pub enabled: bool,
    /// FDC sources: SHA-256 of the loaded zip. Recipe sources: null.
    pub release: Option<String>,
    #[column(
        default = "never",
        check = "status IN ('never', 'running', 'succeeded', 'failed', 'interrupted')"
    )]
    pub status: String,
    #[column(check = "phase IN ('download', 'recipes', 'images', 'foods', 'match', 'nutrition')")]
    pub phase: Option<String>,
    #[column(default = 0)]
    pub done: i64,
    pub total: Option<i64>,
    #[column(check = "length(error) BETWEEN 1 AND 500")]
    pub error: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub last_success_at: Option<String>,
    #[column(default = 0, check = "item_count >= 0")]
    pub item_count: i64,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

/// Discovery prefixes (e.g. Wayback CDX URL prefixes) already enumerated for a library
/// source so restarts and retries resume without re-running discovery queries.
#[SQLiteTable(without_rowid)]
pub struct LibrarySyncPrefix {
    #[column(primary, references = DataSource::id, on_delete = CASCADE)]
    pub source_id: String,
    #[column(primary, check = "length(prefix) BETWEEN 1 AND 300")]
    pub prefix: String,
    #[column(check = "discovered_count >= 0")]
    pub discovered_count: i64,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub completed_at: String,
}

/// Persisted URL queue and per-item checkpoint cursor for resumable background library syncs
/// (such as archived public-domain USDA MyPlate Kitchen captures on web.archive.org).
#[SQLiteTable]
pub struct LibrarySyncItem {
    #[column(primary, autoincrement)]
    pub seq: i64,
    #[column(references = DataSource::id, on_delete = CASCADE)]
    pub source_id: String,
    /// Canonical original URL (`https://myplate.gov/recipes/...`) for deduplication across prefixes.
    #[column(check = "length(canonical_url) BETWEEN 1 AND 1000")]
    pub canonical_url: String,
    /// Original URL as returned by Wayback CDX.
    #[column(check = "length(original_url) BETWEEN 1 AND 1000")]
    pub original_url: String,
    /// Wayback capture timestamp (`YYYYMMDDhhmmss`).
    #[column(check = "length(capture_timestamp) BETWEEN 8 AND 20")]
    pub capture_timestamp: String,
    /// `'pending' | 'ingested' | 'skipped' | 'failed'`
    #[column(
        default = "pending",
        check = "status IN ('pending', 'ingested', 'skipped', 'failed')"
    )]
    pub status: String,
    /// Ingested recipe variation id when `status = 'ingested'`.
    #[column(references = Recipe::id)]
    pub recipe_id: Option<String>,
    #[column(default = 0, check = "attempts >= 0")]
    pub attempts: u32,
    #[column(check = "length(last_error) BETWEEN 1 AND 500")]
    pub last_error: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
}

#[SQLiteIndex(unique, name = "library_sync_item_url")]
pub struct LibrarySyncItemUrl(LibrarySyncItem::source_id, LibrarySyncItem::canonical_url);

#[SQLiteIndex(name = "library_sync_item_cursor")]
pub struct LibrarySyncItemCursor(
    LibrarySyncItem::source_id,
    LibrarySyncItem::status,
    LibrarySyncItem::seq,
);

// ---- Body weight, Apple Health status, schedule completion & cook receipts ----

/// Body weight readings in integer tenths of a pound. Rows are only ever soft-deleted.
#[SQLiteTable(check(
    name = "body_weight_request",
    expr = "(request_id IS NULL) = (request_body IS NULL)"
))]
pub struct BodyWeight {
    #[column(primary, check = "length(id) BETWEEN 1 AND 64")]
    pub id: String,
    #[column(unique)]
    pub request_id: Option<String>,
    pub request_body: Option<String>,
    #[column(check = "weight_tenths_lb BETWEEN 10 AND 15000")]
    pub weight_tenths_lb: u32,
    pub measured_at: String,
    #[column(check = "source IN ('manual', 'appleHealth')")]
    pub source: String,
    #[column(unique, check = "length(external_id) BETWEEN 1 AND 128")]
    pub external_id: Option<String>,
    #[column(check = "length(device_name) BETWEEN 1 AND 120")]
    pub device_name: Option<String>,
    #[column(check = "length(note) BETWEEN 1 AND 500")]
    pub note: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub deleted_at: Option<String>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
    /// The time zone it was logged in (IANA), so its day never moves. Null in rows from before
    /// zones were kept, and from Apple Health, which doesn't say: `places` knows where that was.
    pub zone: Option<String>,
}

#[SQLiteIndex(name = "body_weight_measured")]
pub struct BodyWeightMeasured(BodyWeight::deleted_at, BodyWeight::measured_at);

#[SQLiteIndex(name = "body_weight_moment")]
pub struct BodyWeightMoment(BodyWeight::measured_at);

/// Per-device Apple Health link state and permission toggles (including read-only clinical
/// health records).
#[SQLiteTable]
pub struct HealthDeviceStatus {
    #[column(primary, check = "length(device_id) BETWEEN 1 AND 120")]
    pub device_id: String,
    #[column(check = "length(device_name) BETWEEN 1 AND 120")]
    pub device_name: String,
    #[column(default = false)]
    pub linked: bool,
    #[column(json)]
    pub read_prefs: HealthReadPrefs,
    #[column(json)]
    pub write_prefs: HealthWritePrefs,
    #[column(json)]
    pub records_prefs: HealthRecordsPrefs,
    pub last_synced_at: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
}

/// A workout from Apple Health (`health::workouts`). A measure that never arrived is NULL,
/// never 0. One the owner removes is only soft-deleted, so it isn't imported again. One deleted
/// in Apple Health goes, and `HealthSample` remembers it.
#[SQLiteTable(check(name = "health_workout_span", expr = "ended_at > started_at"))]
pub struct HealthWorkout {
    #[column(primary, check = "length(id) BETWEEN 1 AND 64")]
    pub id: String,
    /// Apple Health's own identifier.
    #[column(unique, check = "length(external_id) BETWEEN 1 AND 100")]
    pub external_id: String,
    #[column(check = "length(activity) BETWEEN 1 AND 80")]
    pub activity: String,
    pub started_at: String,
    pub ended_at: String,
    #[column(check = "active_kcal > 0")]
    pub active_kcal: Option<u32>,
    #[column(check = "avg_bpm > 0")]
    pub avg_bpm: Option<u32>,
    #[column(check = "max_bpm > 0")]
    pub max_bpm: Option<u32>,
    #[column(check = "distance_m > 0")]
    pub distance_m: Option<u32>,
    /// The app or watch that recorded it.
    #[column(check = "length(source_name) BETWEEN 1 AND 120")]
    pub source_name: Option<String>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub created_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[SQLiteIndex(name = "health_workout_started")]
pub struct HealthWorkoutStarted(HealthWorkout::deleted_at, HealthWorkout::started_at);

/// What Apple Health's own identifiers say beyond the rows made from them: which weigh-in a
/// weight sample is, since two apps can write the same one, and what was deleted there, so a late
/// copy doesn't bring it back.
#[SQLiteTable(
    without_rowid,
    check(
        name = "health_sample_says",
        expr = "body_weight_id IS NOT NULL OR deleted_at IS NOT NULL"
    )
)]
pub struct HealthSample {
    #[column(primary, check = "length(id) BETWEEN 1 AND 100")]
    pub id: String,
    #[column(references = BodyWeight::id)]
    pub body_weight_id: Option<String>,
    pub deleted_at: Option<String>,
}

#[SQLiteIndex(name = "health_sample_weight")]
pub struct HealthSampleWeight(HealthSample::body_weight_id);

/// One number over time from Apple Health, as it was measured (`health::readings` says why each
/// one is kept). Times are whole seconds since 1970, and `value` is in thousandths of the kind's
/// unit (`coach_core::health_import::Kind::unit`): there are millions of these. A row never changes.
#[SQLiteTable(
    without_rowid,
    check(name = "health_reading_span", expr = "ended_at > started_at")
)]
pub struct HealthReading {
    /// 1 heart rate, 2 resting heart rate, 3 heart rate variability, 4 steps, 5 active energy,
    /// 6 exercise minutes.
    #[column(primary, check = "kind BETWEEN 1 AND 6")]
    pub kind: i64,
    #[column(primary)]
    pub started_at: i64,
    /// Apple Health's own identifier.
    #[column(primary, check = "length(id) = 16")]
    pub id: Vec<u8>,
    /// NULL: it is of one moment.
    pub ended_at: Option<i64>,
    #[column(check = "value >= 0")]
    pub value: i64,
    #[column(references = HealthSource::id)]
    pub source_id: Option<i64>,
}

/// One stretch of a night, as one device or app saw it. Times as in `HealthReading`.
#[SQLiteTable(
    without_rowid,
    check(name = "health_sleep_span", expr = "ended_at >= started_at")
)]
pub struct HealthSleep {
    #[column(primary)]
    pub started_at: i64,
    /// Apple Health's own identifier.
    #[column(primary, check = "length(id) = 16")]
    pub id: Vec<u8>,
    pub ended_at: i64,
    /// inBed, asleep, core, deep, rem or awake, or a later word of the app's.
    #[column(check = "length(stage) BETWEEN 1 AND 40")]
    pub stage: String,
    #[column(references = HealthSource::id)]
    pub source_id: Option<i64>,
}

/// The watch, phone or app a sample came from.
#[SQLiteTable]
pub struct HealthSource {
    #[column(primary)]
    pub id: i64,
    #[column(unique, check = "length(name) BETWEEN 1 AND 120")]
    pub name: String,
}

/// Identifiers of samples that were deleted in Apple Health, so a late copy doesn't come back.
/// Those of weights and workouts are in `HealthSample`.
#[SQLiteTable(without_rowid)]
pub struct HealthDeleted {
    #[column(primary, check = "length(id) = 16")]
    pub id: Vec<u8>,
}

/// What came of a kind this version can't read, as it came but without places, for the version
/// that can.
#[SQLiteTable(without_rowid)]
pub struct HealthHeld {
    /// The app's name for it.
    #[column(primary, check = "length(kind) BETWEEN 1 AND 100")]
    pub kind: String,
    /// Apple Health's identifier, or a hash of the record when it has none.
    #[column(primary, check = "length(id) BETWEEN 1 AND 100")]
    pub id: String,
    pub units: String,
    #[column(check = "json_valid(record)")]
    pub record: String,
    pub received_at: String,
}

/// The latest of each kind from Apple Health, for Settings > Apple Health, and of a test.
#[SQLiteTable(without_rowid)]
pub struct HealthReceipt {
    #[column(
        primary,
        check = "kind IN ('weight', 'workout', 'sleep_analysis', 'heart_rate', 'resting_heart_rate', 'heart_rate_variability', 'step_count', 'active_energy', 'apple_exercise_time', 'test')"
    )]
    pub kind: String,
    pub received_at: String,
    /// The name of the paired device that sent it.
    pub sender: Option<String>,
    /// What the phone was told.
    pub answer: String,
    /// The latest answer that refused or left out something.
    pub problem: Option<String>,
    pub problem_at: Option<String>,
    /// Until then this kind was answered with success and not kept, so the app has to send it
    /// again.
    pub dropped_until: Option<String>,
    /// While the app sends years of history, oldest first: how far it has come.
    pub arrived_up_to: Option<String>,
}

/// What the owner wants to tell or ask at a doctor's visit.
#[SQLiteTable]
pub struct HealthNote {
    /// The `requestId` it was added with.
    #[column(primary)]
    pub id: String,
    #[column(check = "kind IN ('note', 'question')")]
    pub kind: String,
    #[column(check = "length(text) BETWEEN 1 AND 1000")]
    pub text: String,
    /// The day it is about, `YYYY-MM-DD`.
    #[column(check = "length(day) = 10")]
    pub day: String,
    pub created_at: String,
    pub deleted_at: Option<String>,
}

/// Explicit owner check-off for a schedule block (`PUT/DELETE /v1/schedule/blocks/{id}/done`).
#[SQLiteTable(without_rowid)]
pub struct ScheduleBlockDone {
    #[column(primary, check = "length(block_id) BETWEEN 1 AND 200")]
    pub block_id: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub done_at: String,
}

/// Each time a recipe was cooked: where it is while under way, then what it did. Finishing is
/// done once per row, so a second tab gets the same receipt.
#[SQLiteTable(check(
    name = "cook_finished",
    expr = "(finished_at IS NULL) = (response IS NULL) AND (finished_at IS NULL OR abandoned_at IS NULL)"
))]
pub struct Cook {
    #[column(primary, check = "length(id) BETWEEN 8 AND 64")]
    pub id: String,
    #[column(references = Recipe::id)]
    pub recipe_id: String,
    #[column(default = 1, check = "step >= 1")]
    pub step: u32,
    /// How much is made, against what the recipe says, in thousandths.
    #[column(default = 1000, check = "scale_milli BETWEEN 1 AND 100000")]
    pub scale_milli: u32,
    #[column(json, check = "json_valid(timers)")]
    pub timers: Vec<coach_core::cooking::CookTimer>,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub started_at: String,
    #[column(default = strftime("%Y-%m-%dT%H:%M:%fZ", "now"))]
    pub updated_at: String,
    pub abandoned_at: Option<String>,
    pub finished_at: Option<String>,
    /// Its ingredients were put back.
    pub undone_at: Option<String>,
    #[column(check = "day GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]-[0-3][0-9]'")]
    pub day: Option<String>,
    /// The request that finished it. A retry must match it.
    pub request_body: Option<String>,
    #[column(json, check = "json_valid(response)")]
    pub response: Option<CookCompleteReceipt>,
    /// One serving as the diary would log it. Null when the recipe's nutrition was unknown.
    #[column(json, check = "json_valid(serving)")]
    pub serving: Option<FoodEntry>,
    #[column(default = 1, check = "version >= 1")]
    pub version: u32,
    /// The time zone it was started in (IANA), so its day never moves. Null in rows from before zones
    /// were kept: those were made at home (`places`).
    pub zone: Option<String>,
}

/// At most one cook of a recipe is under way.
#[SQLiteIndex(
    unique,
    name = "cook_open",
    where = "finished_at IS NULL AND abandoned_at IS NULL"
)]
pub struct CookOpen(Cook::recipe_id);

#[SQLiteIndex(name = "cook_recipe")]
pub struct CookRecipe(Cook::recipe_id, Cook::finished_at);

// ---- Paired devices ----

/// The one open pairing code. Used, replaced and cancelled codes are deleted.
#[SQLiteTable(check(name = "pairing_code_singleton", expr = "id = 1"))]
pub struct PairingCode {
    #[column(primary)]
    pub id: i64,
    /// SHA-256 hex of the code; the code itself is shown once and never stored.
    #[column(check = "length(code_hash) = 64")]
    pub code_hash: String,
    #[column(default = 0, check = "failed_attempts >= 0")]
    pub failed_attempts: u32,
    pub created_at: String,
    pub expires_at: String,
}

/// A paired device and its bearer token. Revoking deletes the row.
#[SQLiteTable]
pub struct DeviceToken {
    #[column(primary, check = "length(id) BETWEEN 1 AND 64")]
    pub id: String,
    #[column(check = "length(name) BETWEEN 1 AND 80")]
    pub name: String,
    #[column(check = "platform IN ('iphone', 'watch', 'windows', 'appleHealth')")]
    pub platform: String,
    /// SHA-256 hex of the token; the token itself is sent once and never stored.
    #[column(unique, check = "length(token_hash) = 64")]
    pub token_hash: String,
    pub paired_at: String,
    /// To the minute.
    pub last_used_at: Option<String>,
}

// ---- Notifications ----

/// A browser that gets notifications about the workout: its Web Push subscription. Turning them
/// off deletes the row, and so does the push service when the subscription is dead.
#[SQLiteTable]
pub struct PushDevice {
    /// SHA-256 hex of the endpoint, which the browser can work out too.
    #[column(primary, check = "length(id) = 64")]
    pub id: String,
    #[column(check = "length(name) BETWEEN 1 AND 80")]
    pub name: String,
    /// Where the push service takes messages for it. Whoever knows it could send some, so it is
    /// never shown or logged.
    pub endpoint: String,
    /// The browser's keys that messages are encrypted for: its public key and a shared secret.
    #[column(check = "length(public_key) = 65")]
    pub public_key: Vec<u8>,
    #[column(check = "length(auth) = 16")]
    pub auth: Vec<u8>,
    /// The address it opens the app at.
    pub origin: String,
    pub added_at: String,
    /// When the push service last took a message for it.
    pub last_sent_at: Option<String>,
}

/// The last rest and the last pause that notifications were about, so none is sent twice.
#[SQLiteTable(without_rowid)]
pub struct WorkoutTold {
    #[column(primary, check = "kind IN ('rest', 'pause')")]
    pub kind: String,
    /// When that rest began, or when the owner had last done something before that pause.
    pub since: String,
}

/// The one app that shows the running workout on a phone's lock screen, which the owner connected
/// with a key from it (`live_timer`).
#[SQLiteTable(check(name = "live_timer_singleton", expr = "id = 1"))]
pub struct LiveTimer {
    #[column(primary)]
    pub id: i64,
    /// Sealed under the owner's key (`vault`), and never leaves the server but to that app.
    pub key_sealed: String,
    /// The address a tap on it opens the app at.
    pub origin: String,
    #[column(default = true)]
    pub is_on: bool,
    pub added_at: String,
    /// When the app last took an update.
    pub last_sent_at: Option<String>,
    /// Why the last one failed.
    #[column(check = "problem IN ('refused', 'failed')")]
    pub problem: Option<String>,
    /// The month that `used` counts, in UTC as the app counts it.
    #[column(check = "month GLOB '[0-9][0-9][0-9][0-9]-[01][0-9]'")]
    pub month: String,
    #[column(default = 0, check = "used >= 0")]
    pub used: i64,
    /// Null when that app has no limit.
    #[column(check = "monthly_limit >= 0")]
    pub monthly_limit: Option<i64>,
    /// Something may be on the lock screen. Set before the first is sent, so it is surely ended.
    #[column(default = false)]
    pub is_up: bool,
    /// What it showed last, to send only what changes it.
    #[column(json, check = "json_valid(shown)")]
    pub shown: Option<serde_json::Value>,
}

// ---- Change feed ----

/// The latest change to each entity the apps mirror (`sync`). A newer change replaces the row
/// with one at the end, so `seq` only grows and every entity appears once.
#[SQLiteTable]
pub struct SyncChange {
    #[column(primary, autoincrement)]
    pub seq: i64,
    #[column(
        check = "entity_type IN ('trainingPlan', 'workoutSession', 'trainingSet', 'personalGoal', 'foodLog', 'pantryItem', 'shoppingItem', 'recipe', 'careerLead', 'bodyWeight', 'scheduleDone', 'healthDevice', 'appPreferences')"
    )]
    pub entity_type: String,
    #[column(check = "length(entity_id) BETWEEN 1 AND 200")]
    pub entity_id: String,
    #[column(check = "op IN ('upsert', 'delete')")]
    pub op: String,
    pub changed_at: String,
}

#[SQLiteIndex(unique, name = "sync_change_entity")]
pub struct SyncChangeEntity(SyncChange::entity_type, SyncChange::entity_id);

#[SQLiteIndex(name = "sync_change_age")]
pub struct SyncChangeAge(SyncChange::op, SyncChange::changed_at);

/// Which feed this is, so a cursor from another database is recognised.
#[SQLiteTable(check(name = "sync_feed_singleton", expr = "id = 1"))]
pub struct SyncFeed {
    #[column(primary)]
    pub id: i64,
    #[column(check = "length(feed_id) BETWEEN 1 AND 64")]
    pub feed_id: String,
    /// The last `seq` among deletes dropped for age.
    #[column(default = 0, check = "dropped_through >= 0")]
    pub dropped_through: i64,
}

#[derive(SQLiteSchema)]
pub struct Schema {
    pub training_plan: TrainingPlan,
    pub workout_session: WorkoutSession,
    pub workout_session_finished: WorkoutSessionFinished,
    pub training_set: TrainingSet,
    pub training_set_exercise: TrainingSetExercise,
    pub training_set_session: TrainingSetSession,
    pub planned_days: PlannedDays,
    pub workout_skip: WorkoutSkip,
    pub workout_pause: WorkoutPause,
    pub workout_pause_session: WorkoutPauseSession,
    pub push_device: PushDevice,
    pub workout_told: WorkoutTold,
    pub live_timer: LiveTimer,
    pub zone_change: ZoneChange,
    pub usual_sleep: UsualSleep,
    pub personal_goal: PersonalGoal,
    pub food_log: FoodLog,
    pub food_log_diary: FoodLogDiary,
    pub food_day: FoodDay,
    pub dinner: Dinner,
    pub refused_dish: RefusedDish,
    pub budget_connection: BudgetConnection,
    pub budget_oauth_client: BudgetOauthClient,
    pub budget_auth_request: BudgetAuthRequest,
    pub budget_outbox: BudgetOutbox,
    pub budget_outbox_state: BudgetOutboxState,
    pub grocery_skip: GrocerySkip,
    pub progress_media: ProgressMedia,
    pub progress_media_list: ProgressMediaList,
    pub progress_media_content: ProgressMediaContent,
    pub food_product: FoodProduct,
    pub food_barcode_miss: FoodBarcodeMiss,
    pub pantry_item: PantryItem,
    pub pantry_item_list: PantryItemList,
    pub pantry_item_gtin: PantryItemGtin,
    pub pantry_event: PantryEvent,
    pub pantry_event_item: PantryEventItem,
    pub pantry_event_cook: PantryEventCook,
    pub supplement: Supplement,
    pub supplement_taken: SupplementTaken,
    pub supplement_taken_when: SupplementTakenWhen,
    pub shopping_item: ShoppingItem,
    pub shopping_item_recipe: ShoppingItemRecipe,
    pub career_lead: CareerLead,
    pub career_lead_due: CareerLeadDue,
    pub career_log: CareerLog,
    pub career_log_lead: CareerLogLead,
    pub app_preferences: AppPreferences,
    pub setup_mark: SetupMark,
    pub canonical_ingredient: CanonicalIngredient,
    pub fdc_food: FdcFood,
    pub fdc_food_description: FdcFoodDescription,
    pub fdc_food_key: FdcFoodKey,
    pub fdc_food_key_food: FdcFoodKeyFood,
    pub fdc_nutrient: FdcNutrient,
    pub fdc_portion: FdcPortion,
    pub fdc_portion_food: FdcPortionFood,
    pub ingredient_fdc_map: IngredientFdcMap,
    pub ingredient_fdc_map_food: IngredientFdcMapFood,
    pub ingredient_fdc_rejection: IngredientFdcRejection,
    pub ingredient_fdc_rejection_food: IngredientFdcRejectionFood,
    pub price_observation: PriceObservation,
    pub price_observation_ingredient: PriceObservationIngredient,
    pub price_observation_item: PriceObservationItem,
    pub dish: Dish,
    pub dish_name_key_unique: DishNameKeyUnique,
    pub dish_browse: DishBrowse,
    pub dish_alias: DishNameAlias,
    pub dish_alias_dish: DishAliasDish,
    pub dish_merge_decision: DishMergeDecision,
    pub dish_merge_pair: DishMergePair,
    pub dish_merge_status: DishMergeStatus,
    pub recipe: Recipe,
    pub recipe_list: RecipeList,
    pub recipe_dish: RecipeDish,
    pub recipe_browse: RecipeBrowse,
    pub recipe_source: RecipeSource,
    pub recipe_source_key: RecipeSourceKey,
    pub recipe_source_recipe: RecipeSourceRecipe,
    pub recipe_import_receipt: RecipeImportReceipt,
    pub recipe_ingredient: RecipeIngredient,
    pub recipe_ingredient_canonical: RecipeIngredientCanonical,
    pub recipe_ingredient_position: RecipeIngredientPosition,
    pub recipe_ingredient_key: RecipeIngredientKey,
    pub recipe_step: RecipeStep,
    pub data_source: DataSource,
    pub library_sync_prefix: LibrarySyncPrefix,
    pub library_sync_item: LibrarySyncItem,
    pub library_sync_item_url: LibrarySyncItemUrl,
    pub library_sync_item_cursor: LibrarySyncItemCursor,
    pub body_weight: BodyWeight,
    pub body_weight_measured: BodyWeightMeasured,
    pub body_weight_moment: BodyWeightMoment,
    pub health_device_status: HealthDeviceStatus,
    pub plan_answer: PlanAnswer,
    pub health_workout: HealthWorkout,
    pub health_workout_started: HealthWorkoutStarted,
    pub health_sample: HealthSample,
    pub health_sample_weight: HealthSampleWeight,
    pub health_reading: HealthReading,
    pub health_sleep: HealthSleep,
    pub health_source: HealthSource,
    pub health_deleted: HealthDeleted,
    pub health_held: HealthHeld,
    pub health_receipt: HealthReceipt,
    pub health_note: HealthNote,
    pub schedule_block_done: ScheduleBlockDone,
    pub cook: Cook,
    pub cook_open: CookOpen,
    pub cook_recipe: CookRecipe,
    pub pairing_code: PairingCode,
    pub device_token: DeviceToken,
    pub sync_change: SyncChange,
    pub sync_change_entity: SyncChangeEntity,
    pub sync_change_age: SyncChangeAge,
    pub sync_feed: SyncFeed,
}
