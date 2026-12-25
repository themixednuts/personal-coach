import { clockTime, dayLabel } from '#lib/dates.js';

type Done = { startedAt: string; finishedAt: string };

/** "23:40–00:20", by the clock of the place it was done. */
export const workoutTimes = ({ startedAt, finishedAt }: Done) =>
	`${clockTime(startedAt)}–${clockTime(finishedAt)}`;
/** "Tue, Dec 1 · 23:40–00:20 · 40 min": it belongs to the day it started. */
export const workoutWhen = (workout: Done) => {
	const { startedAt, finishedAt } = workout;
	const minutes = Math.round((Date.parse(finishedAt) - Date.parse(startedAt)) / 60_000);
	return `${dayLabel(startedAt)} · ${workoutTimes(workout)} · ${Math.max(1, minutes)} min`;
};
