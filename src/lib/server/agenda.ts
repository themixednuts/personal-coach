import { Agenda, Expected } from './contracts/today.js';
import { exec, get, segment } from './effect/http.js';

export type { Agenda, Expected } from './contracts/today.js';

/** Today's line (`GET /v1/schedule/day`). */
export const readAgenda = get('/v1/schedule/day', Agenda);

/** Checks a block off, or clears the check (`PUT`/`DELETE /v1/schedule/blocks/{id}/done`). */
export const setBlockDone = (id: string, done: boolean) =>
	exec(done ? 'PUT' : 'DELETE', `/v1/schedule/blocks/${segment(id)}/done`);

/** "What happened?": today's items expected by now that aren't done (`/v1/schedule/expected`). */
export const readExpected = get('/v1/schedule/expected?around=now', Expected);
