/** A workout's clock on screen, from what the server says and the time now. The server decides. */
import { clockTime, dayTime, isoDay } from '#lib/dates.js';
import type { Live } from '#lib/server/plan.js';

export type Clock = { startedAt: string; pausedSec: number; live: Live | null };

/** Where the workout stands at this moment. */
export function standAt({ startedAt, pausedSec, live }: Clock, now: number) {
	const since = (at: string, until: number) =>
		Math.max(0, Math.floor((until - Date.parse(at)) / 1000));
	// Its time came while this page was open: the server says the same when it is asked.
	const idle = !!live && !live.pause && now >= Date.parse(live.pausesAt);
	const pause = idle
		? { at: live.pausesAt, byItself: true, left: false, idleSec: null }
		: (live?.pause ?? null);
	const until = pause ? Date.parse(pause.at) : now;
	const rest = pause || !live?.rest ? null : live.rest;
	return {
		/** Seconds of training so far. */
		elapsed: Math.max(0, since(startedAt, until) - pausedSec),
		pause,
		/** Counts on past the suggested length until the owner ends it. */
		rest: rest && {
			startedAt: rest.startedAt,
			passed: since(rest.startedAt, now),
			seconds: rest.seconds
		}
	};
}
export type Stand = ReturnType<typeof standAt>;

/** When one that was left really ended: with its last set. Null when it may go on, or has none. */
export const endOf = (clock: Pick<Clock, 'live'> | null, stand: Stand | null) =>
	stand?.pause?.left ? (clock?.live?.lastSetAt ?? null) : null;

/** "4:05", "1:02:09". */
export function timer(seconds: number) {
	const two = (n: number) => String(n).padStart(2, '0');
	const minutes = Math.floor(seconds / 60);
	return seconds >= 3600
		? `${Math.floor(minutes / 60)}:${two(minutes % 60)}:${two(seconds % 60)}`
		: `${minutes}:${two(seconds % 60)}`;
}

/** "15:51", with the day when that isn't today. */
export const momentText = (at: string, now: number) =>
	isoDay(at) === isoDay(now) ? clockTime(at) : dayTime(at);

/** Why it is paused, in a sentence. */
export function pauseReason({ byItself, idleSec }: NonNullable<Stand['pause']>) {
	if (!byItself) return 'You paused it.';
	if (idleSec === null) return 'Nothing was logged or tapped for a while.';
	const minutes = Math.max(1, Math.round(idleSec / 60));
	return `Nothing was logged or tapped for ${minutes} ${minutes === 1 ? 'minute' : 'minutes'}.`;
}

/** The next set or round, from the server: "Round 2 of 3", "Goblet Squat, set 2 of 3". */
export function nextText(next: Live['next']) {
	if (!next) return 'All sets done';
	const count = `${next.round} of ${next.rounds}`;
	return next.superset ? `Round ${count}` : `${next.names[0]}, set ${count}`;
}
