import { Effect, Schema } from 'effect';
import { isoDay } from '#lib/dates.js';
import { Again, Diary, Intake, RemovedFood } from './contracts/food.js';
import { exec, get, segment, send } from './effect/http.js';

export { foodSources, type Diary, type EatenBefore } from './contracts/food.js';

export const today = () => isoDay(Date.now());

const diaryPath = (day: string) => `/v1/nutrition/diary/${day}`;

/** One day's food diary. An unknown day is a 404 `CoachHttpError`. */
export const readDiary = (day: string) => get(diaryPath(day), Diary);

/** What the owner logged before, to log again. */
export const readAgain = Effect.map(get('/v1/nutrition/again', Again), ({ foods }) => foods);

/** How much to eat, from the owner's own weight and log, and what is missing to say. */
export const readIntake = get('/v1/nutrition/intake', Intake);

/** The answer to "was that everything?". Null takes it back. */
export const answerDay = (day: string, whole: boolean | null) =>
	whole === null
		? exec('DELETE', `/v1/nutrition/days/${segment(day)}`)
		: exec('PUT', `/v1/nutrition/days/${segment(day)}`, { whole });

export type DiaryEntryInput = {
	requestId: string;
	name: string;
	portion: string;
	source: string;
	calories: string;
	proteinG: string;
	carbsG: string;
	fatG: string;
};

/** Logs food as typed; the server parses and validates the numbers (422 with a message). */
export const logFood = (day: string, input: DiaryEntryInput) => exec('POST', diaryPath(day), input);

/** Corrects an entry that is still as `was`; 409 when it isn't. */
export const changeFood = (day: string, was: RemovedFood['entry'], input: DiaryEntryInput) =>
	exec('PATCH', `${diaryPath(day)}/${segment(input.requestId)}`, { was, ...input });

/** How much of a dish an entry was, where nobody says how many that feeds. 0.5 is half. */
export const shareMeal = (day: string, requestId: string, share: number) =>
	exec('POST', `${diaryPath(day)}/${segment(requestId)}/share`, { share });

/** Removes one entry; the answer is what `restoreFood` needs (null when it was already gone). */
export const removeFood = (day: string, requestId: string) =>
	send('DELETE', `${diaryPath(day)}/${segment(requestId)}`, undefined, Schema.NullOr(RemovedFood));

/** Undoes a `removeFood`: the same entry, back in its place. */
export const restoreFood = (day: string, requestId: string, removed: RemovedFood) =>
	exec('PUT', `${diaryPath(day)}/${segment(requestId)}`, removed);
