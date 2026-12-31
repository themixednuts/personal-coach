import { Agenda, BlockDone, Expected } from './contracts/today.js';
import { exec, get, segment, send } from './effect/http.js';

export type { Agenda, Expected } from './contracts/today.js';

/** Today's line (`GET /v1/schedule/day`). */
export const readAgenda = get('/v1/schedule/day', Agenda);

const donePath = (id: string) => `/v1/schedule/blocks/${segment(id)}/done`;

/** Checks a block off. The answer's id clears it again: a finished career step gets a new one. */
export const checkBlock = (id: string) => send('PUT', donePath(id), undefined, BlockDone);

/** Clears a check; a career step comes back due then. */
export const uncheckBlock = (id: string, due: { day?: string; time?: string } = {}) =>
	exec('DELETE', `${donePath(id)}?${new URLSearchParams(due)}`);

/** "What happened?": today's items expected by now that aren't done (`/v1/schedule/expected`). */
export const readExpected = get('/v1/schedule/expected?around=now', Expected);
