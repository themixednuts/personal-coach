/**
 * The rows of a workout on screen: what is logged, then what is left of the plan with today's
 * numbers in it, and how the sets of a superset make rounds.
 */
import { aimMode } from '#lib/fitness/aim.js';
import { dose } from '#lib/fitness/labels.js';
import {
	lastTime,
	setLabels,
	workingSets,
	type LoadMode,
	type SetKind,
	type SetNumbers,
	type Side
} from '#lib/fitness/sets.js';
import { fromLb, loadIn, type LoadUnit } from '#lib/fitness/units.js';
import type { Exercise, LoggedSet, PlannedExercise } from '#lib/server/plan.js';

/** One set as it is typed. `rpe` is the owner's own rating: blank until they give one. */
export type SetValues = {
	kind: SetKind;
	side: Side;
	mode: LoadMode;
	load: string;
	reps: string;
	rpe: string;
};

/** A logged set, or one to do. */
export type Row = SetValues & {
	/** Sent with the set, and its id once it is logged. */
	id: string;
	version: number;
	/** Added here, on top of the plan's sets. */
	added: boolean;
	/** The owner typed in it, so nothing fills it in again. */
	touched: boolean;
	done: boolean;
	saving: boolean;
};

export type Move = {
	exerciseId: string;
	name: string;
	timed: boolean;
	unloaded: boolean;
	/** Its sets say nothing without a weight. */
	weighted: boolean;
};

export type Ex = Move & {
	restSec: number;
	/** The range, for the spoken cues. */
	target: string;
	plan: PlannedExercise;
	superset: number | null;
	lastDone: string | undefined;
	previous: readonly SetNumbers[];
	guide: Guide | null;
	rows: Row[];
};

export type Guide = Pick<
	Exercise,
	| 'media'
	| 'thumbnailUrl'
	| 'instructions'
	| 'primaryAreas'
	| 'secondaryAreas'
	| 'equipment'
	| 'source'
>;

/** What the server sends of each exercise. */
export type Source = {
	planned: PlannedExercise;
	guide: Guide | null;
	logged: readonly LoggedSet[];
	previous: readonly LoggedSet[];
	lastDone: string | undefined;
	requestIds: readonly string[];
};

const bodyweight = (planned: Pick<PlannedExercise, 'prescriptionRule'>) =>
	planned.prescriptionRule === 'unloaded' || planned.prescriptionRule === 'isometric';

export const moveOf = (planned: PlannedExercise, weighted: readonly string[]): Move => ({
	exerciseId: planned.exerciseId,
	name: planned.name,
	timed: planned.prescription.kind === 'seconds',
	unloaded: bodyweight(planned) && !weighted.includes(planned.exerciseId),
	weighted: weighted.includes(planned.exerciseId)
});

export const typed = (set: SetNumbers, unit: LoadUnit): Omit<SetValues, 'rpe'> => ({
	kind: set.kind,
	side: set.side,
	mode: set.loadMode,
	load: String(loadIn(set, unit) ?? ''),
	reps: String(set.durationSec ?? set.reps ?? '')
});

export const loggedRow = (set: LoggedSet, unit: LoadUnit): Row => ({
	...typed(set, unit),
	rpe: String(set.rpe ?? ''),
	id: set.id,
	version: set.version,
	added: false,
	touched: false,
	done: true,
	saving: false
});

export const blankRow = (over: Partial<Row>): Row => ({
	kind: 'work',
	side: null,
	mode: null,
	load: '',
	reps: '',
	rpe: '',
	id: '',
	version: 0,
	added: false,
	touched: false,
	done: false,
	saving: false,
	...over
});

type Options = {
	unit: LoadUnit;
	weighted: readonly string[];
	/** What was typed and not logged yet, by exercise. */
	drafts: Readonly<Record<string, readonly Row[]>>;
	/** An exercise that gets one more set (without JavaScript). */
	extra: string | null;
	newId: () => string;
};

/**
 * Logged sets first, then the rest of the plan. The same on the server and in the browser. A
 * number is today's target, or last time's, or the weight to begin with; else it stays blank,
 * because the first one has to be real.
 */
export function buildMove(
	{ planned, guide, logged, previous, lastDone, requestIds }: Source,
	{ unit, weighted, drafts, extra, newId }: Options
): Ex {
	const move = moveOf(planned, weighted);
	const done = logged.map((set) => loggedRow(set, unit));
	const kept = (drafts[move.exerciseId] ?? []).filter((d) => !done.some((r) => r.id === d.id));
	// Sets logged in another tab take the place of the first ones still to do here.
	let left = kept.filter((r) => !r.added);
	while (left.length && workingSets([...done, ...left]) > planned.sets) left = left.slice(1);
	const pending = kept.filter((r) => r.added || left.includes(r)).map((r) => ({ ...r }));

	// One side at a time, when that's how it was done today or last time.
	const pattern = done.some((r) => r.kind === 'work') ? done : previous;
	const work = pattern.filter((r) => r.kind === 'work');
	const eachSide = work.length > 0 && work.every((r) => r.side);
	const sideOf = (side: Side) =>
		[...done, ...pending].filter((r) => r.kind === 'work' && r.side === side).length;
	let next = 0;
	const add = (side: Side, added = false) =>
		pending.push(blankRow({ id: requestIds[next++] ?? newId(), side, added }));
	if (eachSide && sideOf('left') !== sideOf('right'))
		add(sideOf('left') > sideOf('right') ? 'right' : 'left');
	while (workingSets([...done, ...pending]) < planned.sets) {
		if (eachSide) add('left');
		add(eachSide ? 'right' : null);
	}
	if (move.exerciseId === extra && !kept.length) add(null, true);

	const ex: Ex = {
		...move,
		restSec: planned.restSec,
		target: dose(planned.prescription),
		plan: planned,
		superset: planned.superset,
		lastDone,
		previous,
		guide,
		rows: [...done, ...pending]
	};
	fillIn(ex, unit);
	return ex;
}

/** Puts today's numbers into the sets still to do, except where the owner typed. */
export function fillIn(move: Ex, unit: LoadUnit) {
	const { rows, plan, previous } = move;
	const { aim } = plan;
	const names = setLabels(rows);
	const before = lastTime(rows, previous);
	const today = rows.findLast((r) => r.done && r.kind === 'work');
	const last = previous.findLast((r) => r.kind === 'work' && r.loadLb !== null);
	rows.forEach((row, i) => {
		if (row.done || row.touched) return;
		const same = before[i] && typed(before[i], unit);
		const usual = same ?? (last && typed(last, unit));
		if (row.kind === 'warmup') {
			if (same) Object.assign(row, { reps: same.reps, load: same.load, mode: same.mode });
			return;
		}
		const nth = (parseInt(names[i], 10) || 1) - 1;
		// Last time was another way of doing it, or never.
		const first = !aim && !!plan.basis;
		const aimed = aim && String(aim.amounts[nth] ?? aim.amounts.at(-1) ?? '');
		row.reps = aimed ?? (first ? (today?.reps ?? '') : (same?.reps ?? ''));
		if (today && (today.load || !move.weighted)) {
			// Today's own weight goes on.
			Object.assign(row, { load: today.load, mode: today.mode });
			return;
		}
		// One weight up or down is only known once it is typed.
		const goal = aim && aim.loadLb !== null && !aim.step ? Math.abs(aim.loadLb) : null;
		const load = goal ?? plan.startLb;
		row.mode = aim ? aimMode(plan, move.guide?.equipment ?? []) : (usual?.mode ?? null);
		row.load = load !== null ? String(fromLb(load, unit)) : aim ? '' : (usual?.load ?? '');
	});
}

export const noLoad = (move: Move, row: SetValues) => move.unloaded && !row.mode;

/** What is still missing before this set says anything. */
export const missing = (move: Move, row: SetValues) =>
	move.weighted && !row.load.trim() ? 'load' : row.reps.trim() ? null : 'reps';

/** "Set 2, left side", "Warm-up". */
export const rowName = (row: SetValues, label: string) =>
	`${row.kind === 'warmup' ? 'Warm-up' : `Set ${parseInt(label, 10)}`}${row.side ? `, ${row.side} side` : ''}`;

/** "10 reps at 15 lb", "30 s". */
export function rowText(move: Move, row: SetValues, unit: LoadUnit) {
	const load = noLoad(move, row) ? '' : row.load.trim().replace(',', '.');
	const amount = `${row.reps} ${move.timed ? 's' : row.reps === '1' ? 'rep' : 'reps'}`;
	const how =
		row.mode === 'added'
			? ` with ${load} ${unit} added`
			: row.mode === 'assisted'
				? ` with ${load} ${unit} of help`
				: ` at ${load} ${unit}`;
	return `${amount}${Number(load) ? how : ''}${row.rpe ? `, RPE ${row.rpe}` : ''}`;
}

/** "10 × 15 lb", "10 × +5 lb", "12 reps", "30 s": for a list, like a finished workout's. */
export function shortText(move: Move, row: SetValues, unit: LoadUnit) {
	const load = noLoad(move, row) ? '' : row.load.trim().replace(',', '.');
	if (!Number(load)) return `${row.reps} ${move.timed ? 's' : row.reps === '1' ? 'rep' : 'reps'}`;
	const sign = row.mode === 'added' ? '+' : row.mode === 'assisted' ? '−' : '';
	return `${row.reps}${move.timed ? ' s' : ''} × ${sign}${load} ${unit}`;
}

/** Moves that take turns stand together: a superset is one item, any other move its own. */
export function blocksOf<T extends { superset: number | null }>(moves: readonly T[]): T[][] {
	const blocks: T[][] = [];
	for (const move of moves) {
		const last = blocks.at(-1);
		if (last && move.superset && last[0].superset === move.superset) last.push(move);
		else blocks.push([move]);
	}
	return blocks;
}

/** A move's working sets by number: the two sides of one stand together. */
function numbered(move: Pick<Ex, 'rows'>) {
	const names = setLabels(move.rows);
	const sets: Row[][] = [];
	move.rows.forEach((row, i) => {
		if (row.kind === 'work') (sets[parseInt(names[i], 10) - 1] ??= []).push(row);
	});
	return sets;
}

export type Round = {
	warmup: boolean;
	/** From 1. */
	number: number;
	of: number;
	/** Each move in order with its sets of this round; none when its sets are all done. */
	turns: { move: Ex; rows: Row[] }[];
};

/** The round a superset is at. Null once every set is done. */
export function roundOf(block: readonly Ex[]): Round | null {
	const left = (row: Row) => !row.done;
	const of = Math.max(0, ...block.map((move) => numbered(move).length));
	const warmups = block.map((move) => {
		const at = move.rows.findIndex(left);
		return move.rows[at]?.kind === 'warmup' ? [move.rows[at]] : [];
	});
	if (warmups.some((rows) => rows.length))
		return {
			warmup: true,
			number: 1,
			of,
			turns: block.map((move, i) => ({ move, rows: warmups[i] }))
		};
	const at = Math.min(
		...block
			.map((move) => numbered(move).findIndex((rows) => rows.some(left)))
			.filter((n) => n >= 0)
	);
	if (!Number.isFinite(at)) return null;
	return {
		warmup: false,
		number: at + 1,
		of,
		turns: block.map((move) => ({ move, rows: numbered(move)[at] ?? [] }))
	};
}

/** The rounds that are over, each move's sets side by side. */
export const roundsBefore = (block: readonly Ex[], round: Round | null) =>
	Array.from(
		{ length: round ? round.number - 1 : Math.max(0, ...block.map((m) => numbered(m).length)) },
		(_, n) => block.map((move) => ({ move, rows: numbered(move)[n] ?? [] }))
	);
