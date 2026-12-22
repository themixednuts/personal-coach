import { Week } from './contracts/today.js';
import { get } from './effect/http.js';

export type { Block, Week } from './contracts/today.js';

/** The same projection as Today, one week at a time (`start` is a `YYYY-MM-DD` Monday). */
export const readWeek = (start: string | null) =>
	get(`/v1/schedule/week${start ? `?start=${start}` : ''}`, Week);
