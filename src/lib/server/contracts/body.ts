/** `/v1/body/*` and `/v1/health/status` contracts (Wave 1.1, endpoints-phase-a.md). */
import { Schema } from 'effect';

const num = Schema.NullOr(Schema.Number);

export const WeightEntry = Schema.Struct({
	id: Schema.String,
	weightLb: Schema.Number,
	measuredAt: Schema.String,
	source: Schema.Literals(['manual', 'appleHealth']),
	deviceName: Schema.NullOr(Schema.String),
	note: Schema.NullOr(Schema.String),
	deltaLb: num,
	deletedAt: Schema.NullOr(Schema.String),
	version: Schema.Number
});
export type WeightEntry = typeof WeightEntry.Type;

export const WeightTrend = Schema.Struct({
	count: Schema.Number,
	latest: Schema.NullOr(
		Schema.Struct({ id: Schema.String, weightLb: Schema.Number, measuredAt: Schema.String })
	),
	avg7dLb: num,
	delta7dLb: num,
	delta30dLb: num,
	minLb: num,
	maxLb: num,
	points: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			measuredAt: Schema.String,
			weightLb: Schema.Number,
			rolling7dLb: num
		})
	)
});
export type WeightTrend = typeof WeightTrend.Type;

/** The first weeks of creatine, which put water on the scale. */
export const Water = Schema.Struct({
	from: Schema.String,
	/** The first day after them. */
	until: Schema.String,
	/** The owner said when they started; else it is when they first logged it. */
	sure: Schema.Boolean
});
export type Water = typeof Water.Type;

/** `GET /v1/body/weight?limit=`. */
export const Weights = Schema.Struct({
	entries: Schema.Array(WeightEntry),
	trend: WeightTrend,
	/** While the days the trend compares are in those weeks. */
	water: Schema.NullOr(Water)
});
export type Weights = typeof Weights.Type;

/** `POST /v1/body/weight`: the saved reading (only what the app reads back). */
export const LoggedWeight = Schema.Struct({ id: Schema.String, weightLb: Schema.Number });

export const readPrefKeys = ['weight', 'workouts', 'heartRate', 'activeEnergy'] as const;
export const writePrefKeys = ['weight', 'workouts', 'food'] as const;
export const recordsPrefKeys = ['allergies', 'medications', 'labResults', 'conditions'] as const;

const prefs = <K extends readonly string[]>(keys: K) =>
	Schema.Struct(
		Object.fromEntries(keys.map((k) => [k, Schema.Boolean])) as {
			[P in K[number]]: typeof Schema.Boolean;
		}
	);

/** `GET /v1/health/status`: Apple Health link state and share choices. */
export const HealthStatus = Schema.Struct({
	deviceId: Schema.String,
	deviceName: Schema.String,
	linked: Schema.Boolean,
	readPrefs: prefs(readPrefKeys),
	writePrefs: prefs(writePrefKeys),
	recordsPrefs: prefs(recordsPrefKeys),
	lastSyncedAt: Schema.NullOr(Schema.String),
	version: Schema.Number
});
export type HealthStatus = typeof HealthStatus.Type;
