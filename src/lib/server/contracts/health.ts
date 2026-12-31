/** `/v1/health/*`: what an iPhone sent from Apple Health, and the notes for a doctor. */
import { Schema } from 'effect';

const DayKind = Schema.Literals([
	'sleep_analysis',
	'heart_rate',
	'resting_heart_rate',
	'heart_rate_variability',
	'step_count',
	'active_energy',
	'apple_exercise_time'
]);
const count = Schema.NullOr(Schema.Number);

/** `GET /v1/health/received`. A kind that never arrived isn't listed. */
export const HealthReceived = Schema.Struct({
	received: Schema.Array(
		Schema.Struct({
			kind: Schema.Union([Schema.Literals(['weight', 'workout']), DayKind]),
			receivedAt: Schema.String,
			sender: Schema.NullOr(Schema.String),
			answer: Schema.String,
			problem: Schema.NullOr(Schema.String),
			problemAt: Schema.NullOr(Schema.String),
			oldestAt: Schema.NullOr(Schema.String),
			newestAt: Schema.NullOr(Schema.String),
			sendAgain: Schema.Boolean,
			arrivedUpTo: Schema.NullOr(Schema.String),
			quiet: Schema.Boolean
		})
	),
	/** The app's "Send test". */
	test: Schema.NullOr(
		Schema.Struct({ receivedAt: Schema.String, sender: Schema.NullOr(Schema.String) })
	),
	/** Kinds that are kept until a later version can read them, by the app's names. */
	later: Schema.Array(Schema.Struct({ kind: Schema.String, receivedAt: Schema.String }))
});

const UsualRange = Schema.NullOr(
	Schema.Struct({
		low: Schema.Number,
		middle: Schema.Number,
		high: Schema.Number,
		days: Schema.Number
	})
);

/** `GET /v1/health/facts?days=` or `?from=&to=`: each day, oldest first. */
export const HealthFacts = Schema.Struct({
	days: Schema.Array(
		Schema.Struct({
			day: Schema.String,
			partial: Schema.Boolean,
			sleep: Schema.NullOr(
				Schema.Struct({
					fellAsleepAt: Schema.String,
					wokeAt: Schema.String,
					asleepMin: Schema.Number,
					stages: Schema.NullOr(
						Schema.Struct({
							coreMin: Schema.Number,
							deepMin: Schema.Number,
							remMin: Schema.Number,
							awakeMin: Schema.Number
						})
					),
					napMin: Schema.Number
				})
			),
			restingBpm: count,
			hrvMs: count,
			steps: count,
			activeKcal: count,
			exerciseMin: count,
			heartRate: Schema.NullOr(
				Schema.Struct({
					lowest: Schema.Number,
					average: Schema.Number,
					highest: Schema.Number
				})
			),
			unfinished: Schema.Array(DayKind)
		})
	),
	usual: Schema.Struct({
		asleepMin: UsualRange,
		restingBpm: UsualRange,
		hrvMs: UsualRange,
		steps: UsualRange,
		activeKcal: UsualRange,
		exerciseMin: UsualRange
	}),
	recorders: Schema.Array(Schema.Struct({ kind: DayKind, name: Schema.NullOr(Schema.String) }))
});

/** `GET /v1/health/notes`: questions first. */
export const HealthNotes = Schema.Struct({
	notes: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			kind: Schema.Literals(['note', 'question']),
			text: Schema.String,
			day: Schema.String
		})
	)
});

/** `GET /v1/health/workouts?from=&to=`, newest first, with the sessions logged in Train. */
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
	),
	sessions: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			title: Schema.String,
			startedAt: Schema.String,
			endedAt: Schema.String,
			/** Of the time in between, what was no training. */
			pausedSec: Schema.Number
		})
	)
});
