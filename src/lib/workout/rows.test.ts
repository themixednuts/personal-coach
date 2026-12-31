/** Which sets make a round, what is in them before the owner types, and when a weight is missing. */
import { describe, expect, it } from 'vite-plus/test';
import type { LoggedSet, PlannedExercise } from '#lib/server/plan.js';
import {
	blocksOf,
	buildMove,
	missing,
	roundOf,
	roundsBefore,
	shortText,
	type Row,
	type Source
} from './rows.js';

const plan = (over: Partial<PlannedExercise>): PlannedExercise => ({
	exerciseId: 'goblet-squat',
	name: 'Goblet Squat',
	primaryAreas: [],
	sets: 3,
	prescription: { kind: 'reps', low: 6, high: 12 },
	prescriptionRule: 'primary',
	restSec: 60,
	lighterLoadNote: null,
	superset: 1,
	perSide: false,
	version: 'full',
	aim: null,
	untilHard: false,
	startLb: null,
	basis: '',
	...over
});
const set = (over: Partial<LoggedSet>) =>
	({
		id: crypto.randomUUID(),
		version: 1,
		kind: 'work',
		side: null,
		loadMode: null,
		loadLb: null,
		loadKg: null,
		reps: 10,
		durationSec: null,
		rpe: null,
		...over
	}) as LoggedSet;
const weighted = ['goblet-squat'];
const move = (planned: Partial<PlannedExercise>, over: Partial<Source> = {}, typed: Row[] = []) => {
	const full = plan(planned);
	return buildMove(
		{
			planned: full,
			guide: null,
			logged: [],
			previous: [],
			lastDone: undefined,
			requestIds: [],
			...over
		},
		{
			unit: 'lb',
			weighted,
			drafts: { [full.exerciseId]: typed },
			extra: null,
			newId: () => crypto.randomUUID()
		}
	);
};
const deadBug = { exerciseId: 'dead-bug', name: 'Dead Bug', prescriptionRule: 'unloaded' } as const;
const inRound = (moves: ReturnType<typeof move>[]) => {
	const round = roundOf(moves);
	return round && [round.number, round.of, ...round.turns.map(({ rows }) => rows.length)];
};

describe('rounds', () => {
	it('a round has a set of each move, and the next begins when all are logged', () => {
		expect(inRound([move({}), move(deadBug)])).toEqual([1, 3, 1, 1]);
		const one = move({}, { logged: [set({})] });
		expect(inRound([one, move(deadBug)])).toEqual([1, 3, 1, 1]);
		expect(roundOf([one, move(deadBug)])?.turns[0].rows[0].done).toBe(true);
		expect(inRound([one, move(deadBug, { logged: [set({})] })])).toEqual([2, 3, 1, 1]);
		const all = [move({ sets: 1 }, { logged: [set({})] })];
		expect(roundOf(all)).toBeNull();
		expect(roundsBefore(all, null)).toHaveLength(1);
	});

	it('a move with fewer sets is left out of the last rounds', () => {
		const long = move({}, { logged: [set({}), set({})] });
		const short = move({ ...deadBug, sets: 2 }, { logged: [set({}), set({})] });
		expect(inRound([long, short])).toEqual([3, 3, 1, 0]);
		expect(roundsBefore([long, short], roundOf([long, short]))).toHaveLength(2);
	});

	it('both sides of a set are in one round', () => {
		const sides = [set({ side: 'left' }), set({ side: 'right' })];
		expect(inRound([move({}, { previous: sides }), move(deadBug)])).toEqual([1, 3, 2, 1]);
		// Changed to one side at a time in the middle: the other side comes first.
		expect(inRound([move({}, { logged: [set({ side: 'left' })] }), move(deadBug)])).toEqual([
			1, 3, 2, 1
		]);
	});

	it('warm-ups come before round 1', () => {
		const warm = move({});
		warm.rows.unshift({ ...warm.rows[0], id: 'w', kind: 'warmup' });
		expect(roundOf([warm, move(deadBug)])).toMatchObject({ warmup: true, number: 1 });
		warm.rows[0].done = true;
		expect(roundOf([warm, move(deadBug)])).toMatchObject({ warmup: false, number: 1 });
	});

	it('only neighbours with the same number are one item', () => {
		const of = (...numbers: (number | null)[]) =>
			blocksOf(numbers.map((superset) => ({ superset }))).map((block) => block.length);
		expect(of(1, 1, null, null, 2, 2, 2)).toEqual([2, 1, 1, 3]);
	});
});

describe('weights', () => {
	it('the first time begins with the lightest there is', () => {
		const first = move({ startLb: 15, basis: 'New here.' });
		expect(first.rows.map((row) => row.load)).toEqual(['15', '15', '15']);
		expect(missing(first, first.rows[0])).toBe('reps');
	});

	it('a weighted move without a weight asks, and no weight is an answer', () => {
		const bare = move({ aim: { loadLb: null, step: null, amounts: [10] } });
		expect(missing(bare, bare.rows[0])).toBe('load');
		expect(missing(bare, { ...bare.rows[0], load: '0' })).toBeNull();
		const bug = move({ ...deadBug, aim: { loadLb: null, step: null, amounts: [10] } });
		expect(missing(bug, bug.rows[0])).toBeNull();
	});

	it('the weight of today goes on, but not a missing one', () => {
		const heavier = move({ startLb: 15 }, { logged: [set({ loadLb: 25 })] });
		expect(heavier.rows[1].load).toBe('25');
		const forgotten = move({ startLb: 15 }, { logged: [set({})] });
		expect(forgotten.rows[1].load).toBe('15');
	});

	it('what was typed stays', () => {
		const typed = { ...move({}).rows[0], load: '35', reps: '5', touched: true };
		expect(move({ startLb: 15 }, {}, [typed]).rows[0]).toMatchObject({ load: '35', reps: '5' });
	});

	it('a set reads short in a list', () => {
		const squat = move({});
		expect(shortText(squat, { ...squat.rows[0], reps: '10', load: '15' }, 'lb')).toBe('10 × 15 lb');
		expect(shortText(squat, { ...squat.rows[0], reps: '1', load: '0' }, 'lb')).toBe('1 rep');
	});
});
