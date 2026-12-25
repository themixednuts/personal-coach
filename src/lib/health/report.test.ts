/** Health screens: gaps are never zero, days still arriving are left out, and nothing counts twice. */
import { assert, describe, it } from '@effect/vitest';
import type { DayKind, HealthDay, HealthWorkout, Received } from '#lib/health.js';
import {
	besideUsual,
	dayWords,
	gaps,
	gapWords,
	latest,
	measures,
	notices,
	noUsualWords
} from './measures.js';
import { allWorkouts, byName, median, overTime, stretches, summary } from './report.js';

const of = (kind: DayKind) => measures.find((m) => m.kind === kind)!;
const steps = of('step_count');
const sleep = of('sleep_analysis');

const day = (date: string, more: Partial<HealthDay> = {}): HealthDay => ({
	day: date,
	partial: !!more.unfinished?.length,
	sleep: null,
	restingBpm: null,
	hrvMs: null,
	steps: null,
	activeKcal: null,
	exerciseMin: null,
	heartRate: null,
	unfinished: [],
	...more
});
const night = (asleepMin: number) => ({
	fellAsleepAt: '2026-12-10T05:00:00Z',
	wokeAt: '2026-12-10T12:00:00Z',
	asleepMin,
	stages: null,
	napMin: 0
});

const today = '2026-12-12';
const days = [
	day('2026-12-07', { steps: 9000 }),
	day('2026-12-08'),
	day('2026-12-09'),
	day('2026-12-10', { steps: 40, unfinished: ['step_count'] }),
	day('2026-12-11', { steps: 7000 }),
	day(today, { steps: 900, sleep: night(400), unfinished: ['step_count', 'sleep_analysis'] })
];

describe('a day beside the others', () => {
	it('today is only "so far", and last night is whole once it is told', () => {
		assert.deepStrictEqual(latest(days, steps, today), {
			whole: { day: '2026-12-11', value: 7000 },
			soFar: 900
		});
		assert.deepStrictEqual(latest(days, sleep, today), {
			whole: { day: today, value: 400 },
			soFar: null
		});
		assert.deepStrictEqual(latest([], steps, today), { whole: null, soFar: null });
		assert.strictEqual(dayWords(today, today, 'sleep_analysis'), 'Last night');
		assert.strictEqual(dayWords('2026-12-11', today, 'step_count'), 'Yesterday');
		assert.strictEqual(dayWords('2026-12-08', today, 'step_count'), 'Tue, Dec 8');
	});

	it('says what a gap means, and that a day without exercise looks like one', () => {
		assert.deepStrictEqual(gaps(days, steps, today), { of: 5, waiting: 1, missing: 2 });
		assert.strictEqual(gaps(days, steps, today, '2026-12-09').missing, 1);
		assert.strictEqual(
			gapWords({ waiting: 1, missing: 2 }, 'step_count'),
			"2 days without data. 1 day hasn't fully arrived yet, so it isn't compared."
		);
		assert.strictEqual(
			gapWords({ waiting: 0, missing: 1 }, 'sleep_analysis'),
			'1 night without data.'
		);
		assert.match(
			gapWords({ waiting: 0, missing: 3 }, 'apple_exercise_time'),
			/no exercise or no data/
		);
		assert.strictEqual(gapWords({ waiting: 0, missing: 0 }, 'step_count'), 'No days missing.');
	});

	it('says why there is no usual range yet', () => {
		const lately = Array.from({ length: 28 }, (_, n) =>
			day(`2026-11-${String(n + 1).padStart(2, '0')}`)
		);
		const some = lately.map((d, n) => (n % 3 ? d : { ...d, steps: 5000 }));
		assert.match(noUsualWords(some, steps), /after 14 days/);
		// A few late days wouldn't be enough either.
		const late = some.map((d, n) => (n > 25 ? { ...d, unfinished: ['step_count' as const] } : d));
		assert.match(noUsualWords(late, steps), /after 14 days/);
		const coming = lately.map((d) => ({ ...d, steps: 5, unfinished: ['step_count' as const] }));
		assert.match(noUsualWords(coming, steps), /once more days have fully arrived/);
	});

	it('is set beside the usual range without judging it', () => {
		const usual = { low: 50, middle: 53, high: 56, days: 20 };
		assert.strictEqual(besideUsual(49, usual), 'Below your usual');
		assert.strictEqual(besideUsual(56, usual), 'In your usual range');
		assert.strictEqual(besideUsual(57, usual), 'Above your usual');
	});
});

describe('what the phone is doing', () => {
	const got = (kind: Received['kind'], more: Partial<Received> = {}): Received => ({
		kind,
		receivedAt: '2026-12-12T10:00:00.000Z',
		sender: null,
		answer: '',
		problem: null,
		problemAt: null,
		oldestAt: null,
		newestAt: null,
		sendAgain: false,
		arrivedUpTo: null,
		quiet: false,
		...more
	});
	const words = { day: (at: string) => at.slice(0, 10), dayTime: (at: string) => at.slice(0, 16) };
	const titles = (...received: Received[]) => notices({ received }, words).map((n) => n.title);

	it('is only told when it matters, each with one step', () => {
		assert.deepStrictEqual(titles(), []);
		assert.deepStrictEqual(titles(got('step_count')), []);
		const arriving = got('heart_rate', { arrivedUpTo: '2024-03-03T10:00:00.000Z' });
		const [notice] = notices({ received: [arriving, got('step_count')] }, words);
		assert.strictEqual(notice.title, 'Older data is still arriving');
		assert.include(notice.text, 'heart rate up to 2024-03-03');
		assert.include(notice.steps, 'Actually Free Health Data');
	});

	it('tells a quiet phone from one quiet kind', () => {
		const old = { quiet: true, receivedAt: '2026-12-10T17:05:00.000Z' };
		assert.deepStrictEqual(titles(got('heart_rate', old), got('step_count', old)), [
			'Nothing new from your iPhone since 2026-12-10T17:05'
		]);
		// Weight is weekly, so it isn't late yet, but nothing came since either.
		const weight = got('weight', { receivedAt: '2026-12-09T08:00:00.000Z' });
		assert.deepStrictEqual(titles(got('heart_rate', old), weight), [
			'Nothing new from your iPhone since 2026-12-10T17:05'
		]);
		assert.deepStrictEqual(titles(got('sleep_analysis', old), got('step_count')), [
			'No new sleep for a while'
		]);
	});
});

describe('the page for a doctor', () => {
	it('counts only whole days, and names the longest gap', () => {
		assert.deepStrictEqual(summary(days, steps), {
			days: 2,
			of: 6,
			middle: 8000,
			lowest: 7000,
			highest: 9000,
			waiting: 2,
			gap: { from: '2026-12-08', to: '2026-12-09', days: 2 }
		});
		const none = summary([day('2026-12-07')], steps);
		assert.deepStrictEqual([none.middle, none.lowest, none.days, none.gap], [null, null, 0, null]);
		const beats = day(today, { heartRate: { lowest: 48, average: 70, highest: 171 } });
		const range = summary([beats], of('heart_rate'));
		assert.deepStrictEqual([range.lowest, range.middle, range.highest], [48, 70, 171]);
		assert.isNull(median([]));
	});

	it('goes by weeks from Monday, and by months over half a year', () => {
		assert.deepStrictEqual(stretches('2026-12-02', '2026-12-15').list, [
			{ from: '2026-12-02', to: '2026-12-06' },
			{ from: '2026-12-07', to: '2026-12-13' },
			{ from: '2026-12-14', to: '2026-12-15' }
		]);
		const year = stretches('2026-01-15', '2026-12-31');
		assert.isTrue(year.months);
		assert.deepStrictEqual(year.list[0], { from: '2026-01-15', to: '2026-01-31' });
		assert.strictEqual(year.list.length, 12);
	});

	const measured = (id: string, activity: string, sessionId: string | null): HealthWorkout => ({
		id,
		activity,
		startedAt: '2026-12-08T17:00:00.000Z',
		endedAt: '2026-12-08T17:45:00.000Z',
		activeKcal: 300,
		avgBpm: 120,
		maxBpm: 150,
		distanceM: null,
		sourceName: 'Watch',
		sessionId
	});
	const session = {
		id: 's1',
		title: 'Full body',
		startedAt: '2026-12-08T17:02:00.000Z',
		endedAt: '2026-12-08T17:40:00.000Z'
	};

	it('has a workout that was recorded twice once, with what the watch measured', () => {
		const all = allWorkouts(
			[measured('w1', 'Strength', 's1'), measured('w2', 'Running', null)],
			[session, { ...session, id: 's2' }]
		);
		assert.strictEqual(all.length, 3);
		const both = all.find((w) => w.id === 's1')!;
		assert.deepStrictEqual(
			[both.minutes, both.maxBpm, both.from],
			[45, 150, 'Personal Coach and Watch']
		);
		assert.deepStrictEqual(byName(all)[0], {
			name: 'Full body',
			count: 2,
			minutes: 83,
			middleBpm: 120,
			highestBpm: 150
		});
	});

	it('puts everything in its week, and says when workouts are unknown', () => {
		const range = { from: '2026-12-07', to: today };
		const weights = [{ at: '2026-12-08T15:00:00.000Z', lb: 180, from: null }];
		const known = overTime(range, days, weights, allWorkouts([], [session]), [steps]);
		assert.deepStrictEqual(known.rows[0].weight, { middle: 180, count: 1 });
		assert.deepStrictEqual(known.rows[0].workouts, { count: 1, minutes: 38 });
		assert.strictEqual(known.rows[0].values[0].days, 2);
		assert.isNull(overTime(range, days, null, null, [steps]).rows[0].workouts);
	});
});
