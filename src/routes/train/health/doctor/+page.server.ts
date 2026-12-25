import { Effect, Schema } from 'effect';
import { isCalendarDay, isoDay, plusDays } from '#lib/dates.js';
import { readAllWeights } from '#lib/server/body.js';
import { whenAvailable } from '#lib/server/effect/errors.js';
import { decodeRequest, textField } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import {
	addNote,
	readAllWorkouts,
	readFacts,
	readNotes,
	readReceived,
	removeNote,
	restoreNote
} from '#lib/server/health.js';
import type { Actions, PageServerLoad } from './$types.js';

const longest = 366;

/** The period asked for, or the last three months. */
function period(url: URL, today: string) {
	const from = url.searchParams.get('from') ?? '';
	const to = url.searchParams.get('to') ?? '';
	const usual = { from: plusDays(today, -90), to: today };
	if (!from && !to) return { ...usual, problem: null };
	if (!isCalendarDay(from) || !isCalendarDay(to))
		return { ...usual, problem: 'Choose a first and a last day.' };
	if (from > to) return { ...usual, problem: 'The first day has to come before the last.' };
	if (to > today) return { ...usual, problem: 'Choose days until today.' };
	if (from < plusDays(to, 1 - longest)) return { ...usual, problem: 'Choose a year or less.' };
	return { from, to, problem: null };
}

/** Train · Health · For a doctor's visit: what was measured in a period, to print. */
export const load: PageServerLoad = async (event) => {
	event.setHeaders({ 'cache-control': 'private, no-store' });
	event.depends('coach:health');
	const now = new Date();
	const today = isoDay(now);
	const { from, to, problem } = period(event.url, today);
	// Midnight to midnight where the coach is, like every day here.
	const start = new Date(`${from}T00:00`);
	const end = new Date(`${plusDays(to, 1)}T00:00`);
	const [facts, mail, weights, workouts, notes] = await runLoad(
		event,
		Effect.all(
			[
				readFacts({ from, to }),
				whenAvailable(readReceived),
				whenAvailable(readAllWeights),
				whenAvailable(readAllWorkouts(start, end)),
				whenAvailable(readNotes)
			],
			{ concurrency: 'unbounded' }
		)
	);
	return {
		from,
		to,
		problem,
		today,
		now: now.getTime(),
		facts,
		mail,
		/** Null when they didn't load, like the next two. */
		weights:
			weights?.entries
				.filter(({ measuredAt }) => isoDay(measuredAt) >= from && isoDay(measuredAt) <= to)
				.map((entry) => ({
					at: entry.measuredAt,
					lb: entry.weightLb,
					from: entry.source === 'manual' ? null : (entry.deviceName ?? 'Apple Health')
				})) ?? null,
		workouts,
		notes,
		eachWorkout: event.url.searchParams.has('workouts'),
		eachDay: event.url.searchParams.has('each'),
		requestId: crypto.randomUUID()
	};
};

const NoteForm = Schema.Struct({
	requestId: textField,
	kind: Schema.Literals(['note', 'question']),
	text: textField,
	day: textField
});
const IdForm = Schema.Struct({ id: Schema.NonEmptyString });

/** The page with its period, without the action's own name. */
function back(url: URL) {
	const query = new URLSearchParams([...url.searchParams].filter(([key]) => !key.startsWith('/')));
	return `/train/health/doctor${query.size ? `?${query}` : ''}#notes`;
}

export const actions: Actions = {
	add: (event) => {
		let typed = { kind: 'question', text: '', day: '' };
		return runAction(
			event,
			Effect.gen(function* () {
				const form = yield* decodeRequest(NoteForm)(event.request);
				typed = form;
				yield* addNote({
					requestId: form.requestId,
					kind: form.kind,
					text: form.text,
					// A question belongs to no day.
					...(form.kind === 'note' && form.day ? { day: form.day } : {})
				});
				return { added: form.kind };
			}),
			{
				redirectTo: () => back(event.url),
				failure: (failed) => ({
					typed,
					message: failed.status === 422 ? failed.message : "Couldn't save it. Try again."
				})
			}
		);
	},

	remove: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { id } = yield* decodeRequest(IdForm)(event.request);
				yield* removeNote(id);
				return { removed: id };
			}),
			{
				redirectTo: () => back(event.url),
				failure: () => ({ message: "Couldn't remove it. Try again." })
			}
		),

	restore: (event) =>
		runAction(
			event,
			Effect.gen(function* () {
				const { id } = yield* decodeRequest(IdForm)(event.request);
				yield* restoreNote(id);
				return { restored: id };
			}),
			{
				redirectTo: () => back(event.url),
				failure: () => ({ message: "Couldn't bring it back. Try again." })
			}
		)
};
