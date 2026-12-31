/** Shakes and supplements the owner takes (`/v1/supplements`). */
import { clockTime } from '#lib/dates.js';
import { Supplements, Taken, type Supplement } from './contracts/supplements.js';
import { exec, get, segment, send } from './effect/http.js';

export type { Part, Supplement, SupplementItem, Supplements } from './contracts/supplements.js';

const path = '/v1/supplements';
const one = (id: string) => `${path}/${segment(id)}`;

export const readSupplements = get(path, Supplements);

/** With the ids the forms of a page send, so a form sent twice changes one thing. */
export const takeable = (view: Supplements) => ({
	...view,
	items: view.items.map((item) => ({
		...item,
		requestId: crypto.randomUUID(),
		tubs: item.tubs.map((tub) => ({ ...tub, requestId: crypto.randomUUID() }))
	}))
});

/** Keeps a new one; sending it again with the same `requestId` keeps one. */
export const addSupplement = (requestId: string, supplement: Supplement) =>
	send('POST', path, { requestId, supplement }, Supplements);

/** A stale version is a 409. */
export const changeSupplement = (id: string, version: number, supplement: Supplement) =>
	send('PUT', one(id), { version, supplement }, Supplements);

/** What was taken stays logged. */
export const removeSupplement = (id: string) => exec('DELETE', one(id));
export const restoreSupplement = (id: string) => exec('POST', `${one(id)}/restore`);

/** Logs one, now. `seen`: how many times the page says it was taken, so a stale page adds none. */
export const takeSupplement = (
	id: string,
	input: { requestId: string; servings?: number; seen?: number }
) => send('POST', `${one(id)}/taken`, input, Taken);

/** Takes that back, also in the diary and the kitchen. */
export const untake = (id: string) => exec('DELETE', `${path}/taken/${segment(id)}`);

export const takenText = ({ name, amount, at, already }: Taken) =>
	already
		? `${name} is already logged, at ${clockTime(at)}.`
		: `Logged ${name}${amount ? `, ${amount}` : ''}.`;
