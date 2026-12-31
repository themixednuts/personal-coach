/** An open workout is what Train and Week show, by how it stands. */
import { render } from 'svelte/server';
import { expect, test, vi } from 'vite-plus/test';
import type { Live } from '#lib/server/plan.js';
import week from '../../../crates/coach-server/tests/fixtures/contracts/schedule-week.json';
import WeekPage from '../../routes/week/+page.svelte';
import OpenCard from './OpenCard.svelte';

vi.mock('./going.svelte.js', () => ({ liveWorkout: () => ({ workout: null }) }));

const at = (time: string) => `2026-12-30T${time}:00.000-06:00`;
const words = (html: string) =>
	html
		.replace(/<!--.*?-->|<style.*?<\/style>/gs, '')
		.replace(/<[^>]+>/g, ' ')
		.replace(/\s+/g, ' ');
const card = (live: Partial<Live>, now: string) => {
	const open = {
		id: 'w1',
		title: 'Lower body · Home gym',
		loggedAt: null,
		startedAt: at('15:32'),
		pausedSec: 0,
		live: {
			pause: null,
			pausesAt: at('15:58'),
			rest: null,
			lastSetAt: at('15:51'),
			next: null,
			...live
		},
		moves: [
			{ id: 'goblet-squat', name: 'Goblet Squat', thumbnailUrl: null, done: 3, sets: 3 },
			{ id: 'deadlift', name: 'Deadlift', thumbnailUrl: null, done: 1, sets: 2 }
		]
	};
	return words(render(OpenCard, { props: { open, now: Date.parse(now) } }).body);
};

test('one that goes on has its sets so far and one way back', () => {
	const text = card({}, at('15:52'));
	expect(text).toContain('Lower body · Home gym');
	expect(text).toContain('In progress');
	expect(text).toMatch(/Sets done 4 ?\/ 5/);
	expect(text).toContain('Resume workout');
	expect(text).not.toContain('Finish as of');
});

test('a rest can be ended from there', () => {
	const text = card({ rest: { startedAt: at('15:51'), seconds: 60 } }, at('15:53'));
	expect(text).toMatch(/Resting.*Rest 2:00.*Ready.*Resume workout/);
});

test('one that was left offers its real end first', () => {
	const pause = { at: at('15:58'), byItself: true, left: true, idleSec: 420 };
	const text = card({ pause }, '2026-12-31T00:39:00.000-06:00');
	expect(text).toContain('Paused at 15:58. Nothing was logged or tapped for 7 minutes.');
	expect(text).toMatch(/Finish as of 15:51.*Resume workout/);
	expect(card({ pause: { ...pause, left: false } }, at('16:10'))).not.toContain('Finish as of');
});

test('Week has it on its day instead of "Nothing logged"', () => {
	const [first, second] = week.days.map((day) => day.date);
	const open = {
		id: 'w1',
		title: 'Lower body · Home gym',
		startedAt: `${first}T15:32:00.000-06:00`,
		loggedAt: null,
		ofEveningBefore: false,
		sets: 7
	};
	const days = week.days.slice(0, 2).map((day) => ({ ...day, blocks: [] }));
	const log = {
		workouts: [open],
		foods: 0,
		kcal: null,
		kcalPartial: false,
		health: [],
		weightLb: null
	};
	const show = (workouts: object[]) => {
		const data = {
			week: { ...week, today: second, days },
			skipped: null,
			requestIds: {},
			logged: { [first]: { ...log, workouts } },
			trained: {}
		};
		return words(render(WeekPage, { props: { data, form: null, params: {} } as never }).body);
	};
	expect(show([])).toContain('Nothing logged');
	const text = show([open]);
	expect(text).not.toContain('Nothing logged');
	expect(text).toMatch(/15:32 Train Lower body · Home gym 7 sets so far Open/);
});
