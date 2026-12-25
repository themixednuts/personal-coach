/**
 * `/v1/fitness/*` contracts. The plan is a whole document the app reads and PUTs back, so its
 * contract lists every key the server sends (a key left out here would be dropped on save).
 */
import { moveLessonIds } from '#lib/fitness/lessons/index.js';
import { Schema } from 'effect';

const num = Schema.NullOr(Schema.Number);
const text = Schema.NullOr(Schema.String);

export const dayTypes = ['fullBody', 'upper', 'lower', 'push', 'pull', 'legs'] as const;
export const goals = ['strength', 'muscleGrowth', 'general', 'endurance'] as const;
export const experiences = ['beginner', 'intermediate', 'advanced'] as const;
export const splitModes = ['automatic', 'fullBody', 'upperLower', 'pushPullLegs'] as const;
export const regions = ['lowerBack', 'shoulder', 'knee', 'wristElbow', 'hipAnkle', 'neck'] as const;
export const bandLevels = ['extraLight', 'light', 'medium', 'heavy', 'extraHeavy'] as const;

const DayType = Schema.Literals(dayTypes);
const Goal = Schema.Literals(goals);
const Experience = Schema.Literals(experiences);
const Region = Schema.Literals(regions);
const Unit = Schema.Literals(['lb', 'kg']);

/** Single pieces, so a pair is 2. Null when the owner hasn't said. */
const piece = { weight: Schema.Number, unit: Unit, count: num };
export const Piece = Schema.Struct(piece);

/** What a place's gear weighs. An empty list means the owner hasn't said, never "none". */
export const GearSizes = Schema.Struct({
	dumbbells: Schema.Array(Piece),
	/** A gym's rack, or handles whose weight is set (`adjustable`). Beside the fixed ones. */
	dumbbellRange: Schema.NullOr(
		Schema.Struct({
			min: Schema.Number,
			max: Schema.Number,
			step: Schema.Number,
			unit: Unit,
			adjustable: Schema.Boolean,
			count: num
		})
	),
	kettlebells: Schema.Array(Piece),
	/** Without plates. */
	bars: Schema.Array(
		Schema.Struct({ kind: Schema.Literals(['barbell', 'ezBar', 'plasticBarbell']), ...piece })
	),
	plates: Schema.Array(Piece),
	bands: Schema.Array(Schema.Literals(bandLevels)),
	/** `weight` is fully loaded; `step` is what comes off at a time. */
	vest: Schema.NullOr(Schema.Struct({ weight: Schema.Number, unit: Unit, step: num }))
});

/** In a row. 0 is "not one yet"; null is "not sure", and a workout finds out. */
const Ability = Schema.Struct({ reps: num, answeredOn: text });

export const Location = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	isDefault: Schema.Boolean,
	equipment: Schema.Array(Schema.String),
	/** What the owner said isn't there. Gear in neither list was never asked about. */
	without: Schema.Array(Schema.String),
	sizes: GearSizes
});

/** `GET /v1/fitness/plan` (and the body of `PUT`). */
export const Plan = Schema.Struct({
	version: Schema.Number,
	goal: Goal,
	/** The most important first. The body weight target is in `/v1/goals`. */
	targets: Schema.Array(
		Schema.Struct({
			exerciseId: Schema.String,
			/** Null is "better at it", without a number. */
			measure: Schema.NullOr(
				Schema.Union([
					Schema.Struct({ kind: Schema.Literal('reps'), reps: Schema.Number }),
					/** On a bodyweight move, what is added to the owner's own weight. */
					Schema.Struct({
						kind: Schema.Literal('load'),
						weight: Schema.Number,
						unit: Unit,
						reps: Schema.Number
					}),
					Schema.Struct({ kind: Schema.Literal('seconds'), seconds: Schema.Number })
				])
			),
			by: text
		})
	),
	experience: Schema.NullOr(Experience),
	/** A move that is left out was never answered. */
	ability: Schema.Struct({
		pullUps: Schema.optionalKey(Ability),
		pushUps: Schema.optionalKey(Ability)
	}),
	daysPerWeek: num,
	preferredDays: Schema.Array(Schema.String),
	sessionMinutes: num,
	splitMode: Schema.Literals(splitModes),
	focus: Schema.NullOr(DayType),
	locations: Schema.Array(Location),
	limitations: Schema.Array(
		Schema.Struct({
			region: Region,
			severity: Schema.Literals(['avoidLoading', 'modify']),
			active: Schema.Boolean,
			/** The owner's own words. */
			note: text
		})
	),
	exercisePrefs: Schema.Record(Schema.String, Schema.Literals(['prefer', 'exclude'])),
	units: Unit,
	defaultRestSec: num,
	includeWarmup: Schema.Boolean
});

/** `POST /v1/fitness/plan/locations/presets/{preset}`. */
export const LocationPreset = Schema.Struct({
	preset: Schema.String,
	name: Schema.String,
	equipment: Schema.Array(Schema.String)
});

export const PlannedExercise = Schema.Struct({
	exerciseId: Schema.String,
	name: Schema.String,
	primaryAreas: Schema.Array(Schema.String),
	sets: Schema.Number,
	/** Working-set target: reps for dynamic exercises, seconds for isometric holds. */
	prescription: Schema.Struct({
		kind: Schema.Literals(['reps', 'seconds']),
		low: Schema.Number,
		high: Schema.Number
	}),
	prescriptionRule: Schema.Literals(['primary', 'assistance', 'unloaded', 'isometric']),
	restSec: Schema.Number,
	lighterLoadNote: text,
	/** Exercises with the same number are done back to back, resting after the last. */
	superset: num,
	/** The reps are for each side. */
	perSide: Schema.Boolean,
	/** `lowering`: only the lowering part. `slow`: three seconds down. */
	version: Schema.Literals(['full', 'lowering', 'slow']),
	/** What to do in each set; null until something was logged. */
	aim: Schema.NullOr(
		Schema.Struct({
			/** Below zero when a band or a machine helps. */
			loadLb: num,
			/** One weight up or down from `loadLb`, when nobody said what that weight is. */
			step: Schema.NullOr(Schema.Literals(['up', 'down'])),
			amounts: Schema.Array(Schema.Number)
		})
	),
	/** Why this target, in a sentence with its numbers. */
	basis: Schema.String
});

/** What the plan does differently because of the log, what it asks, and what it says once. */
export const PlanChange = Schema.Struct({
	key: Schema.String,
	kind: Schema.Literals([
		'heavier',
		'lighter',
		'harder',
		'swap',
		/** The owner changed an answer, and the plan follows. Said until the next workout is done. */
		'setup',
		'easierWeek',
		'afterBreak',
		'fewerDays',
		/** A question: one set less today? */
		'lessToday',
		/** Said once: the plan stays as it is. */
		'gear',
		'moreTime'
	]),
	exerciseId: text,
	text: Schema.String,
	/** Today's plan does it. */
	applied: Schema.Boolean,
	/** The owner said yes, no or another weight. */
	answered: Schema.Boolean
});

/** `GET /v1/fitness/plan/today`: the generated workout and why. */
export const Workout = Schema.Struct({
	title: Schema.String,
	dayType: DayType,
	locationId: Schema.String,
	locationName: Schema.String,
	minutes: Schema.Number,
	includeWarmup: Schema.Boolean,
	/** What the session should take, warm-up included. */
	estimatedMinutes: Schema.Number,
	/** Which of the day type's sessions this is, from 0. */
	variant: Schema.Number,
	easier: Schema.NullOr(Schema.Literals(['today', 'week'])),
	exercises: Schema.Array(PlannedExercise),
	changes: Schema.Array(PlanChange),
	/** Muscles nothing at this place trains directly. */
	gaps: Schema.Array(Schema.Struct({ area: Schema.String, helpedBy: text })),
	rationale: Schema.Struct({
		policy: Schema.String,
		evidence: Schema.Array(Schema.String),
		inputs: Schema.Struct({
			goal: Goal,
			experienceUsed: Experience,
			daysPerWeek: num,
			/** Fewer than planned when fewer were trained lately. */
			daysUsed: Schema.Number,
			windowDays: Schema.Number,
			locationSource: Schema.String,
			minutesSource: Schema.String,
			activeLimitations: Schema.Array(Schema.Struct({ region: Region }))
		}),
		split: Schema.String,
		dayTypeSource: Schema.String,
		dayTypes: Schema.Array(
			Schema.Struct({ dayType: DayType, setsInWindow: Schema.Number, lastTrained: text })
		),
		areaSets: Schema.Array(Schema.Struct({ area: Schema.String, sets: Schema.Number })),
		candidates: Schema.Number,
		excluded: Schema.Array(
			Schema.Struct({
				reason: Schema.String,
				region: Schema.optionalKey(Region),
				count: Schema.Number
			})
		)
	})
});

const Best = Schema.Struct({
	/** Below zero when a band or a machine helps. */
	loadLb: num,
	amount: Schema.Number
});

const outlook = Schema.Literals([
	'reached',
	/** No gear for it here, or the owner leaves it out. */
	'notPlanned',
	/** Nothing logged, or too little to tell. */
	'tooEarly',
	/** Coming closer, with no day to reach it by. */
	'closer',
	'onTrack',
	'late',
	/** Far too fast for how it has gone. */
	'unlikely',
	/** No closer than weeks ago. */
	'level'
]);

/** `GET /v1/fitness/plan/progress`: how it goes, from logged sets and weigh-ins only. */
export const TrainProgress = Schema.Struct({
	/** Trained in the last four weeks, the most trained first. */
	exercises: Schema.Array(
		Schema.Struct({
			exerciseId: Schema.String,
			name: Schema.String,
			direction: Schema.Literals(['up', 'level', 'down', 'tooEarly']),
			first: Best,
			now: Best,
			/** Between the two. */
			days: Schema.Number,
			sessions: Schema.Number,
			/** `amount` is in seconds. */
			hold: Schema.Boolean
		})
	),
	sessionsToTell: Schema.Number,
	/** The owner's exercise targets, the most important first. */
	targets: Schema.Array(
		Schema.Struct({
			exerciseId: Schema.String,
			name: Schema.String,
			outlook,
			/** The best so far and the target, as short texts: "5", "10 in a row". */
			now: text,
			goal: text,
			by: text,
			/** 0 to 1, when both are numbers. */
			share: num,
			text: Schema.String
		})
	),
	weight: Schema.NullOr(
		Schema.Struct({
			outlook,
			nowLb: num,
			goalLb: Schema.Number,
			by: text,
			text: Schema.String
		})
	),
	/** Holding on counts as progress then. */
	loseFat: Schema.Boolean,
	/** In the last seven days. */
	daysTrained: Schema.Number,
	daysPlanned: num,
	/** From Apple Health, the last seven days. Null can also mean that nothing was sent. */
	cardioMinutes: num
});

export const ExerciseSummary = Schema.Struct({
	id: Schema.String,
	name: Schema.String,
	primaryAreas: Schema.Array(Schema.String),
	equipment: Schema.Array(Schema.String),
	category: Schema.String,
	level: Schema.String,
	mediaKind: Schema.Literals(['video3d', 'images', 'none']),
	thumbnailUrl: text
});

/** `GET /v1/fitness/exercises?q&muscle&equipment&limit&offset`. */
export const ExercisePage = Schema.Struct({
	total: Schema.Number,
	limit: Schema.Number,
	offset: Schema.Number,
	items: Schema.Array(ExerciseSummary)
});

/** `GET /v1/fitness/plan/sessions/{id}/choices?q&instead&otherGear`. */
export const ExerciseChoices = Schema.Struct({
	items: Schema.Array(ExerciseSummary),
	/** Found, but the workout's place doesn't have the gear. */
	noGear: Schema.Number
});

const ClipCue = Schema.Struct({ atMs: Schema.Number, label: Schema.String, cue: Schema.String });

export const ExerciseMedia = Schema.Union([
	Schema.Struct({
		kind: Schema.Literal('video3d'),
		url: Schema.String,
		posterUrl: Schema.String,
		title: Schema.String,
		credit: Schema.String,
		license: Schema.String,
		sourceUrl: Schema.String,
		/** Keyframes on the real clip, when the catalog has them. */
		cues: Schema.optionalKey(Schema.Array(ClipCue))
	}),
	Schema.Struct({
		kind: Schema.Literal('image'),
		url: Schema.String,
		license: Schema.String,
		sourceUrl: Schema.String,
		/** Only on photos somebody checked against the instructions. */
		shows: Schema.optionalKey(Schema.Literals(['start', 'finish']))
	})
]);

/** `GET /v1/fitness/exercises/{id}`. */
export const Exercise = Schema.Struct({
	...ExerciseSummary.fields,
	primaryMuscles: Schema.Array(Schema.String),
	secondaryMuscles: Schema.Array(Schema.String),
	secondaryAreas: Schema.Array(Schema.String),
	instructions: Schema.Array(Schema.String),
	media: Schema.Array(ExerciseMedia),
	lessons: Schema.Array(Schema.Literals(moveLessonIds)),
	source: Schema.Struct({
		name: Schema.String,
		license: Schema.String,
		licenseUrl: Schema.String,
		attribution: Schema.String,
		url: Schema.String
	})
});

/** One logged set; also what `PUT /v1/fitness/plan/sets/{id}` answers. */
export const SetResult = Schema.Struct({
	/** To correct or remove it. */
	id: Schema.String,
	version: Schema.Number,
	/** Warm-ups count toward no total. */
	kind: Schema.Literals(['work', 'warmup']),
	side: Schema.NullOr(Schema.Literals(['left', 'right'])),
	reps: num,
	durationSec: num,
	loadLb: num,
	/** Exactly as typed, when it was typed in kilograms. */
	loadKg: num,
	/** On top of the lifter's own weight, or taken off it. Null for an ordinary load. */
	loadMode: Schema.NullOr(Schema.Literals(['added', 'assisted'])),
	/** The owner's own rating of perceived exertion; null when they gave none. */
	rpe: num,
	performedAt: Schema.String,
	workoutSessionId: text
});

/** `GET /v1/fitness/plan/sets?exerciseId=`: newest first. */
export const SetHistory = Schema.Struct({
	sets: Schema.Array(SetResult)
});

/** Working sets only; a left and a right one together are one. */
const ExerciseTotals = {
	sets: Schema.Number,
	reps: Schema.Number,
	durationSec: Schema.Number,
	volumeLb: num
};

export const SessionSummary = Schema.Struct({
	...ExerciseTotals,
	exercises: Schema.Array(
		Schema.Struct({ exerciseId: Schema.String, name: Schema.String, ...ExerciseTotals })
	)
});

/** Of a workout logged on a later day. Its other times then only say which day it was on. */
const loggedAt = Schema.optionalKey(Schema.String);

/** A pinned session: the workout fixed at start, and the sets logged against it. */
export const Session = Schema.Struct({
	id: Schema.String,
	version: Schema.Number,
	startedAt: Schema.String,
	finishedAt: text,
	loggedAt,
	workout: Schema.Struct({
		title: Workout.fields.title,
		dayType: DayType,
		locationId: Schema.String,
		locationName: Schema.String,
		minutes: Schema.Number,
		includeWarmup: Schema.Boolean,
		exercises: Workout.fields.exercises,
		changes: Workout.fields.changes,
		/** Exercises that can be done as only their lowering part: pull-ups and push-ups. */
		canLower: Schema.Array(Schema.String)
	}),
	/** Sets logged against this session, grouped by exercise in the workout's order. */
	logged: Schema.Array(
		Schema.Struct({ exerciseId: Schema.String, name: Schema.String, sets: Schema.Array(SetResult) })
	),
	summary: Schema.optionalKey(SessionSummary)
});

/** `GET /v1/fitness/plan/sessions?active=true`: the unfinished session, or null. */
export const ActiveSession = Schema.NullOr(Session);

/** `POST /v1/fitness/plan/sessions/{id}/finish`: the session with its summary. */
export const FinishedSession = Schema.Struct({ ...Session.fields, summary: SessionSummary });

/** `POST /v1/fitness/plan/sessions`: only the id is read back. */
export const StartedSession = Schema.Struct({ id: Schema.String });

/** `GET /v1/fitness/summary?date=`. */
export const DaySummary = Schema.Struct({
	date: Schema.String,
	setsLogged: Schema.Number,
	exercises: Schema.Number,
	activeSessionId: text,
	finishedSessions: Schema.Array(
		Schema.Struct({
			id: Schema.String,
			title: Schema.String,
			startedAt: Schema.String,
			finishedAt: Schema.String,
			loggedAt,
			/** The one planned for the evening before, done after midnight. */
			ofEveningBefore: Schema.Boolean,
			sets: Schema.Number
		})
	)
});
