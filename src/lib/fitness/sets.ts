/** How logged sets are numbered, matched with last time and written out. The server owns the totals. */
import { loadIn, type LoadUnit } from './units.js';

export type SetKind = 'work' | 'warmup';
export type Side = 'left' | 'right' | null;
export type LoadMode = 'added' | 'assisted' | null;
type Kinded = { kind: SetKind; side: Side };
export type SetNumbers = Kinded & {
	reps: number | null;
	durationSec: number | null;
	loadLb: number | null;
	loadKg: number | null;
	loadMode: LoadMode;
};

/** Working sets as the server counts them: a left and a right one together are one. */
export function workingSets(sets: readonly Kinded[]) {
	const of = (side: Side) => sets.filter((s) => s.kind === 'work' && s.side === side).length;
	return of(null) + Math.max(of('left'), of('right'));
}

/** What each row is called: "1", "W" for a warm-up, "2L" and "2R" for the sides of one set. */
export function setLabels(rows: readonly Kinded[]) {
	let last = 0;
	const alone: Record<'left' | 'right', number[]> = { left: [], right: [] };
	return rows.map(({ kind, side }) => {
		if (kind === 'warmup') return side ? `W${side === 'left' ? 'L' : 'R'}` : 'W';
		if (!side) return String(++last);
		// The other side of a set already on the list, else a set of its own.
		const number = alone[side === 'left' ? 'right' : 'left'].shift();
		if (number === undefined) alone[side].push(++last);
		return `${number ?? last}${side === 'left' ? 'L' : 'R'}`;
	});
}

/** For each row, the set of last time it repeats: the same kind and side, in the same place. */
export function lastTime<S extends Kinded>(rows: readonly Kinded[], previous: readonly S[]) {
	const seen = new Map<string, number>();
	return rows.map(({ kind, side }) => {
		const key = `${kind}${side}`;
		const nth = seen.get(key) ?? 0;
		seen.set(key, nth + 1);
		const same = previous.filter((p) => p.kind === kind);
		const sided = same.filter((p) => p.side === side);
		// Done on both sides last time and one at a time now, or the other way round.
		const pool = sided.length ? sided : side ? same.filter((p) => !p.side) : [];
		return pool[nth];
	});
}

const signed = (mode: LoadMode, text: string) =>
	mode === 'added' ? `+${text}` : mode === 'assisted' ? `−${text}` : text;

/** "95", or on a bodyweight move "+10" (added) and "−20" (assisted). Empty without a load. */
export const loadText = (set: SetNumbers, unit: LoadUnit) => {
	const load = loadIn(set, unit);
	return load === null ? '' : signed(set.loadMode, String(load));
};

/** "8 × 95 lb", "8 reps", "30 s × +10 lb", "8 × −20 lb". */
export function setText(set: SetNumbers, unit: LoadUnit) {
	const load = loadText(set, unit);
	if (set.durationSec !== null) return `${set.durationSec} s${load ? ` × ${load} ${unit}` : ''}`;
	if (set.reps === null) return '—';
	return load ? `${set.reps} × ${load} ${unit}` : `${set.reps} ${set.reps === 1 ? 'rep' : 'reps'}`;
}

/** A gap worth saying. Shorter ones are a normal week off. */
const LONG_AGO_DAYS = 14;

/** "Last done 9 weeks ago" once it was a while: the fact, and nothing about what to do. */
export function longAgo(at: string | undefined, now: number) {
	if (!at) return null;
	const days = Math.floor((now - Date.parse(at)) / 86_400_000);
	if (days < LONG_AGO_DAYS) return null;
	if (days >= 365) return 'Last done over a year ago';
	return `Last done ${Math.floor(days / 7)} weeks ago`;
}
