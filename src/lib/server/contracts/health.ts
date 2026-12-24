/** `/v1/health/received` and `/v1/health/workouts`: what an iPhone sent from Apple Health. */
import { Schema } from 'effect';

/** `GET /v1/health/received`. A kind that never arrived isn't listed. */
export const HealthReceived = Schema.Struct({
	received: Schema.Array(
		Schema.Struct({
			kind: Schema.Literals([
				'weight',
				'workout',
				'sleep_analysis',
				'heart_rate',
				'resting_heart_rate',
				'heart_rate_variability',
				'step_count',
				'active_energy',
				'apple_exercise_time'
			]),
			receivedAt: Schema.String,
			sender: Schema.NullOr(Schema.String),
			answer: Schema.String,
			problem: Schema.NullOr(Schema.String),
			problemAt: Schema.NullOr(Schema.String),
			oldestAt: Schema.NullOr(Schema.String),
			newestAt: Schema.NullOr(Schema.String),
			sendAgain: Schema.Boolean
		})
	),
	/** The app's "Send test". */
	test: Schema.NullOr(
		Schema.Struct({ receivedAt: Schema.String, sender: Schema.NullOr(Schema.String) })
	),
	/** Kinds that are kept until a later version can read them, by the app's names. */
	later: Schema.Array(Schema.Struct({ kind: Schema.String, receivedAt: Schema.String }))
});

/** `GET /v1/health/workouts?from=&to=`, newest first. */
export const HealthWorkouts = Schema.Struct({
	workouts: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			activity: Schema.String,
			startedAt: Schema.String,
			endedAt: Schema.String,
			activeKcal: Schema.NullOr(Schema.Number),
			avgBpm: Schema.NullOr(Schema.Number),
			maxBpm: Schema.NullOr(Schema.Number),
			distanceM: Schema.NullOr(Schema.Number),
			sourceName: Schema.NullOr(Schema.String),
			sessionId: Schema.NullOr(Schema.String)
		})
	)
});
