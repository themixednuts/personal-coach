import { clockTime, dayLabel } from '#lib/dates.js';

type Done = { startedAt: string; finishedAt: string; loggedAt?: string; pausedSec: number };

/** "23:40–00:20", by the clock of the place it was done; null when only its day is known. */
export const workoutTimes = ({ startedAt, finishedAt, loggedAt }: Omit<Done, 'pausedSec'>) =>
	loggedAt ? null : `${clockTime(startedAt)}–${clockTime(finishedAt)}`;
/** "Tue, Dec 1 · 23:40–00:20 · 40 min": it belongs to the day it started. A pause is no training. */
export const workoutWhen = (workout: Done) => {
	const { startedAt, finishedAt } = workout;
	const times = workoutTimes(workout);
	if (!times) return dayLabel(startedAt);
	const paused = Math.round(workout.pausedSec / 60);
	const seconds = (Date.parse(finishedAt) - Date.parse(startedAt)) / 1000 - workout.pausedSec;
	const minutes = `${Math.max(1, Math.round(seconds / 60))} min`;
	return [dayLabel(startedAt), times, minutes, paused && `${paused} min paused`]
		.filter(Boolean)
		.join(' · ');
};
