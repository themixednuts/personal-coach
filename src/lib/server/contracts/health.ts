/** `/v1/health/received` and `/v1/health/workouts`: what an iPhone sent from Apple Health. */
import { Schema } from 'effect';

/** `GET /v1/health/received`. A kind that never arrived isn't listed. */
export const HealthReceived = Schema.Struct({
	received: Schema.Array(
		Schema.Struct({
			kind: Schema.Literals(['weight', 'workout']),
			receivedAt: Schema.String,
			sender: Schema.NullOr(Schema.String),
			answer: Schema.String,
			problem: Schema.NullOr(Schema.String),
			problemAt: Schema.NullOr(Schema.String),
			kept: Schema.Number,
			newestAt: Schema.NullOr(Schema.String)
		})
	),
	/** The app's "Send test". */
	test: Schema.NullOr(
		Schema.Struct({ receivedAt: Schema.String, sender: Schema.NullOr(Schema.String) })
	),
	/** What the app also sends, which isn't kept. */
	unused: Schema.Array(Schema.Struct({ name: Schema.String, receivedAt: Schema.String }))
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
