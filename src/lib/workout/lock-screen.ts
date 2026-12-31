/** What the lock screen can show of a workout, in words. */
import type { LiveTimer } from '#lib/server/live-timer.js';
import { monthDay } from '#lib/dates.js';

/** So many before it shows less, the owner hears of it. */
const HEADS_UP = 30;

/** What the owner should know about the live timer. Null when all is well. */
export function timerNote(timer: LiveTimer): string | null {
	const { problem, used, limit, simpleFrom } = timer;
	if (problem === 'refused')
		return "PushWard doesn't take the coach's key any more. Connect it again with a new one.";
	const said = problem ? "The last update didn't reach PushWard. " : '';
	if (limit === null) return said.trim() || null;
	const left = limit - used;
	// Noon, so that it is that day everywhere.
	const until = monthDay(`${timer.resetsOn}T12:00:00`);
	if (left <= 0)
		return `${said}This month's ${limit} free updates are used up. The live timer comes back on ${until}.`;
	if (left <= simpleFrom)
		return `${said}${used} of ${limit} free updates are used. Until ${until} it only shows how long the workout has gone on.`;
	if (left <= simpleFrom + HEADS_UP)
		return `${said}${used} of ${limit} free updates are used. From ${limit - simpleFrom} on, until ${until}, it only shows how long the workout has gone on.`;
	return said.trim() || null;
}
