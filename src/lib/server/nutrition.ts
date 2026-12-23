import { Diary } from './contracts/food.js';
import { exec, get } from './effect/http.js';

export { foodSources, type Diary } from './contracts/food.js';

export const today = () => new Intl.DateTimeFormat('sv-SE').format(new Date());

const diaryPath = (day: string) => `/v1/nutrition/diary/${day}`;

/** One day's food diary. An unknown day is a 404 `CoachHttpError`. */
export const readDiary = (day: string) => get(diaryPath(day), Diary);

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

/** Undoes one `logFood`, by the request it was logged with. */
export const unlogFood = (day: string, requestId: string) =>
	exec('DELETE', `${diaryPath(day)}/${encodeURIComponent(requestId)}`);
