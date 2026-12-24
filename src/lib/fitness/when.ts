import { clockIn, clockTime, dayLabel } from '#lib/dates.js';

type Done = { startedAt: string; finishedAt: string; zone?: string | undefined };

/** "23:40–00:20", by the clock of the place it was done. */
export const workoutTimes = ({ startedAt, finishedAt, zone }: Done) =>
	`${clockTime(clockIn(startedAt, zone))}–${clockTime(clockIn(finishedAt, zone))}`;
/** "Tue, Dec 1 · 23:40–00:20 · 40 min": it belongs to the day it started. */
export const workoutWhen = (workout: Done) => {
	const { startedAt, finishedAt, zone } = workout;
	const minutes = Math.round((Date.parse(finishedAt) - Date.parse(startedAt)) / 60_000);
	return `${dayLabel(clockIn(startedAt, zone))} · ${workoutTimes(workout)} · ${Math.max(1, minutes)} min`;
};
