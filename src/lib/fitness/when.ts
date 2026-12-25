import { clockTime, dayLabel } from '#lib/dates.js';

type Done = { startedAt: string; finishedAt: string; loggedAt?: string };

/** "23:40–00:20", by the clock of the place it was done; null when only its day is known. */
export const workoutTimes = ({ startedAt, finishedAt, loggedAt }: Done) =>
	loggedAt ? null : `${clockTime(startedAt)}–${clockTime(finishedAt)}`;
/** "Tue, Dec 1 · 23:40–00:20 · 40 min": it belongs to the day it started. */
export const workoutWhen = (workout: Done) => {
	const { startedAt, finishedAt } = workout;
	const times = workoutTimes(workout);
	if (!times) return dayLabel(startedAt);
	const minutes = Math.round((Date.parse(finishedAt) - Date.parse(startedAt)) / 60_000);
	return `${dayLabel(startedAt)} · ${times} · ${Math.max(1, minutes)} min`;
};
