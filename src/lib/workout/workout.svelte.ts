/**
 * The open workout: its sets, which exercise is on screen, its clock, and every change to it. The
 * screen's parts share this one object. The server is the truth; what is typed and not logged yet
 * is kept for this tab.
 */
import type { ActionResult } from '$app/forms';
import { goto } from '$app/navigation';
import { page } from '$app/state';
import { onMount, tick, untrack } from 'svelte';
import { nudge, say } from '#lib/cues/speaker.svelte.js';
import { cueText } from '#lib/cues/templates.js';
import { spokenTarget } from '#lib/fitness/aim.js';
import { lastTime, setLabels, workingSets } from '#lib/fitness/sets.js';
import { postAction, unanswered } from '#lib/ui/action.js';
import { refreshQuietly } from '#lib/ui/connection.svelte.js';
import { closeSheet, openSheet } from '#lib/ui/sheet.svelte.js';
import { showToast } from '#lib/ui/toast.svelte.js';
import type { PageData } from '../../routes/train/workout/$types.js';
import type { LiveWorkout } from './going.svelte.js';
import { standAt, type Clock } from './live.js';
import {
	blankRow,
	blocksOf,
	buildMove,
	fillIn,
	loggedRow,
	missing,
	moveOf,
	noLoad,
	roundOf,
	rowName,
	rowText,
	typed,
	type Ex,
	type Move,
	type Row,
	type SetValues
} from './rows.js';

export type Turn = { move: Ex; row: Row };
export type Field = 'load' | 'reps' | 'rpe';
/** The set a sheet is about: a logged one, or one to do (`row`). */
export type OpenSet = Move & {
	id: string;
	version: number;
	done: boolean;
	label: string;
	row: Row | null;
};
type Drafts = Record<string, Row[]>;
type Stored = { unit: string; picked: string | null; drafts: Drafts };

/** A tap on the screen says the owner is there. Often enough for the server to know. */
const TOUCH_EVERY = 45_000;

const problem = (result: ActionResult, fallback: string) => {
	if (unanswered(result))
		return "Not confirmed: it may be saved already. Try again, it won't be done twice.";
	const message = result.type === 'failure' ? result.data?.message : null;
	return typeof message === 'string' ? message : fallback;
};

export class Workout {
	#source: () => PageData;
	/** The workout's own data. It keeps its reference when only the layout reloads. */
	data = $derived.by(() => this.#source());
	unit = $derived(this.data.plan.units);
	session = $derived(this.data.session);
	url = $derived(`/train/workout?session=${this.session.id}`);
	/** One that goes on now, and not one that is logged on a later day. */
	running = $derived(!this.session.finishedAt && !this.session.loggedAt);

	exercises = $state<Ex[]>([]);
	blocks = $derived(blocksOf(this.exercises));
	/** The page's script runs: the keypad, timers and sheets work. */
	mounted = $state(false);
	/** A change to the workout or to one set is on its way. */
	busy = $state(false);
	#drafts: Drafts = {};
	#store = $derived(`coach:workout:${this.session.id}`);

	constructor(source: () => PageData, live: LiveWorkout) {
		this.#source = source;
		this.exercises = untrack(() => this.#build());
		// It stays on screen when its last set is logged; Ready, Next or the strip moves on.
		this.pickedId = untrack(() => this.block?.[0].exerciseId ?? null);
		// Deriveds keep the rows until this page's own data changes, not on the minute refresh.
		const rows = $derived(this.data.exercises);
		const extra = $derived(this.data.extra);
		$effect.pre(() => {
			void [rows, extra, this.unit];
			untrack(() => (this.exercises = this.#build()));
		});
		onMount(() => {
			this.mounted = true;
			this.#remember();
			this.#ticked = Date.now();
			const id = setInterval(() => (this.#ticked = Date.now()), 500);
			return () => clearInterval(id);
		});
		$effect(() => this.#keep());
		$effect(() => this.#onTime());
		// The bar on the other screens and the small window follow what happens here.
		$effect(() => {
			const { id, startedAt, workout } = this.session;
			if (this.running) live.workout = { id, title: workout.title, startedAt, ...this.#clock };
			else if (untrack(() => live.workout?.id) === id) live.workout = null;
		});
	}

	#build = () =>
		this.data.exercises.map((source) =>
			buildMove(source, {
				unit: this.unit,
				weighted: this.session.workout.weighted,
				drafts: this.#drafts,
				extra: this.data.extra,
				newId: () => crypto.randomUUID()
			})
		);

	/** A reload or Back loses nothing, and a set whose answer got lost goes out under the same id. */
	#remember() {
		try {
			if (this.session.finishedAt) return sessionStorage.removeItem(this.#store);
			const stored = JSON.parse(sessionStorage.getItem(this.#store) ?? 'null') as Stored | null;
			if (stored?.unit !== this.unit) return;
			this.#drafts = stored.drafts;
			this.exercises = this.#build();
			const { picked } = stored;
			if (!page.url.searchParams.has('ex') && this.exercises.some((e) => e.exerciseId === picked))
				this.pickedId = picked;
		} catch {
			// Storage is off or was changed by hand: the page starts from what is logged.
		}
	}
	#keep() {
		if (!this.mounted || this.session.finishedAt) return;
		this.#drafts = Object.fromEntries(
			this.exercises.map((e) => [
				e.exerciseId,
				e.rows.filter((r) => !r.done).map((r) => ({ ...r, saving: false }))
			])
		);
		const stored: Stored = { unit: this.unit, picked: this.pickedId, drafts: this.#drafts };
		try {
			sessionStorage.setItem(this.#store, JSON.stringify(stored));
		} catch {
			// Without storage a reload starts from what is logged.
		}
	}

	// ---- The clock: rest and pause ----

	/** From the server with the page, then from the answer to each change until it is read again. */
	#clock = $derived<Pick<Clock, 'live' | 'pausedSec'>>({
		live: this.session.live ?? null,
		pausedSec: this.session.pausedSec
	});
	#ticked = $state<number | null>(null);
	/** The time on the clock, which starts at the server's. */
	now = $derived(this.#ticked ?? this.data.now);
	stand = $derived(
		standAt(
			{
				startedAt: this.session.startedAt,
				pausedSec: this.#clock.pausedSec,
				live: this.#clock.live
			},
			this.now
		)
	);
	live = $derived(this.#clock.live);
	lastSetAt = $derived(this.live?.lastSetAt ?? null);

	/** Pause, going on and the rest. The screen changes at once, and back when it didn't work. */
	async clock(change: 'pause' | 'goOn' | 'ready' | 'rest' | 'length', seconds?: number) {
		const before = this.#clock;
		const { live } = before;
		if (live && change === 'ready') this.#clock = { ...before, live: { ...live, rest: null } };
		if (live?.rest && change === 'length' && seconds)
			this.#clock = { ...before, live: { ...live, rest: { ...live.rest, seconds } } };
		const result = await this.#send('clock', {
			change,
			exerciseId: this.block?.[0]?.exerciseId ?? '',
			seconds: seconds ?? ''
		});
		if (this.#take(result)) return true;
		this.#clock = before;
		if (unanswered(result) && (await refreshQuietly('coach:workout'))) return false;
		showToast(problem(result, "Couldn't change it. Try again."));
		return false;
	}
	/** Ready: on to what comes next, which is another exercise once this one is done. */
	ready = () => {
		if (this.block && !this.round && this.nextBlock >= 0) this.show(this.nextBlock);
		else if (this.block && this.block.length > 1) window.scrollTo({ top: 0 });
		// Answered with the keyboard: carry on typing in what is next.
		if (!this.pointer) void this.focusNext();
		return this.clock('ready');
	};

	#touched = Date.now();
	/** Something was tapped or typed here. */
	touch() {
		if (!this.running || this.stand.pause || Date.now() - this.#touched < TOUCH_EVERY) return;
		this.#touched = Date.now();
		void this.#send('clock', { change: 'touch' }).then((result) => this.#take(result));
	}
	/** The answer says how the workout stands now. */
	#take(result: ActionResult) {
		if (result.type !== 'success') return false;
		const clock = result.data?.clock as Pick<Clock, 'live' | 'pausedSec'> | undefined;
		if (clock) this.#clock = clock;
		return true;
	}

	/** What was already said, by when the rest or the running stretch began. */
	#said = '';
	#onTime() {
		const { rest, pause } = this.stand;
		if (!this.mounted || !this.running) return;
		if (rest && rest.passed >= rest.seconds && this.#said !== rest.startedAt) {
			this.#said = rest.startedAt;
			const due = Date.parse(rest.startedAt) + rest.seconds * 1000;
			untrack(() => {
				nudge(due);
				this.#sayNext(due, true);
			});
		}
		// It paused while this page was open: ask, another screen may have been in use.
		if (pause && pause.idleSec === null && pause.byItself && this.#said !== pause.at) {
			this.#said = pause.at;
			void refreshQuietly('coach:workout');
		}
	}
	/** Spoken cues: templates with slots from the plan and this workout only. */
	#sayNext(due = Date.now(), afterRest = false) {
		const turns = this.toLog;
		if (!turns.length) {
			const next = this.blocks[this.nextBlock]?.[0];
			if (!next) return;
			const sets = workingSets(next.rows.filter((r) => !r.done));
			const slots = { exercise: next.name, sets, dose: spokenTarget(next.plan) };
			return say('nextExercise', cueText('nextExercise', slots), due);
		}
		const texts = turns
			.filter(({ row }, i) => i === turns.findIndex((t) => t.move === turns[i].move) && !row.done)
			.map(({ move, row }) => {
				const n = parseInt(setLabels(move.rows)[move.rows.indexOf(row)], 10) || 1;
				return {
					exercise: move.name,
					n,
					total: workingSets(move.rows),
					dose: spokenTarget(move.plan, n)
				};
			});
		const text = [
			afterRest ? cueText('restDone', texts[0]) : null,
			...texts.map((slots) => cueText('nextSet', slots))
		]
			.filter(Boolean)
			.join(' ');
		say(afterRest ? 'restDone' : 'nextSet', text || null, due);
	}

	// ---- What is on screen ----

	/** The next exercise with sets to do, unless one was picked (`?ex=`, or a tap). */
	pickedId = $state<string | null>(null);
	#left = (block: readonly Ex[]) => block.some((e) => e.rows.some((r) => !r.done));
	#current = $derived(this.blocks.findIndex(this.#left));
	focus = $derived.by(() => {
		const id = this.pickedId ?? page.url.searchParams.get('ex');
		const at = this.blocks.findIndex((block) => block.some((e) => e.exerciseId === id));
		return Math.max(0, at >= 0 ? at : this.#current);
	});
	block = $derived(this.blocks[this.focus] ?? null);
	/** The set, or the round of a superset, that is next here. */
	round = $derived(this.block && roundOf(this.block));
	/** What "Log" logs: the next set, or what is left of the round. */
	toLog = $derived.by((): Turn[] => {
		if (!this.block || !this.round) return [];
		if (this.block.length === 1) {
			const [move] = this.block;
			return [{ move, row: move.rows.find((r) => !r.done)! }];
		}
		return this.round.turns.flatMap(({ move, rows }) =>
			rows.filter((row) => !row.done).map((row) => ({ move, row }))
		);
	});
	nextBlock = $derived(this.blocks.findIndex((b, i) => i !== this.focus && this.#left(b)));
	allDone = $derived(this.#current < 0);
	/** "round 2", "set 3, left side": what is logged next. */
	nextName = $derived.by(() => {
		const { block, round, toLog } = this;
		if (!block || !round || !toLog.length) return '';
		if (block.length > 1) return round.warmup ? 'warm-up' : `round ${round.number}`;
		const [{ move, row }] = toLog;
		return rowName(row, setLabels(move.rows)[move.rows.indexOf(row)]).toLowerCase();
	});
	show(index: number) {
		this.pickedId = this.blocks[index][0].exerciseId;
		this.active = null;
		window.scrollTo({ top: 0 });
	}
	/** The guide in a sheet; without JavaScript the link goes to the exercise's page. */
	openGuide = (event: MouseEvent, move: Ex) => {
		event.preventDefault();
		void openSheet('guide', move.exerciseId);
	};
	pick = (event: MouseEvent, index: number) => {
		event.preventDefault();
		this.show(index);
		// Picked with the keyboard: carry on typing in its first set.
		if (!this.pointer) void this.focusNext();
	};

	// ---- Entering numbers: the keypad for touch, typing for a mouse and keyboard ----

	/** What last touched the page: a tablet can have a mouse, a laptop a touchscreen. */
	pointer = '';
	active = $state<{ id: string; field: Field } | null>(null);
	padOpen = $state(false);
	padHeight = $state(0);
	#fresh = true;
	#turn = (id: string): Turn | null => {
		for (const move of this.block ?? [])
			for (const row of move.rows) if (row.id === id && !row.done) return { move, row };
		return null;
	};
	target = $derived.by((): (Turn & { field: Field; label: string }) | null => {
		const { active } = this;
		const turn = (active && this.#turn(active.id)) || this.toLog[0];
		if (!turn) return null;
		const field =
			active?.id === turn.row.id ? active.field : (missing(turn.move, turn.row) ?? 'reps');
		const label = setLabels(turn.move.rows)[turn.move.rows.indexOf(turn.row)];
		return { ...turn, field, label };
	});
	/** The keypad is up. */
	entering = $derived(this.padOpen && !!this.target);

	enter(input: HTMLInputElement, row: Row, field: Field) {
		if (row.done) return;
		this.active = { id: row.id, field };
		this.#fresh = true;
		this.padOpen = this.pointer
			? this.pointer !== 'mouse'
			: matchMedia('(pointer: coarse)').matches;
		// Selecting also focuses, which would pull a quick Tab back.
		if (!this.padOpen)
			requestAnimationFrame(() => document.activeElement === input && input.select());
	}
	closePad = () => {
		this.padOpen = false;
		if (document.activeElement instanceof HTMLInputElement) document.activeElement.blur();
	};
	/** What − and + change the selected cell by. */
	step = $derived(this.target?.field === 'rpe' ? 0.5 : 1);
	type(row: Row, field: Field, value: string) {
		row[field] = value;
		row.touched = true;
	}
	press = (key: string) => {
		const { target } = this;
		if (!target) return;
		const { row, field } = target;
		const value = row[field];
		let next = value;
		if (key === 'back') next = value.slice(0, -1);
		else if (key === 'clear') next = '';
		else if (key === 'more' || key === 'less') {
			const changed = (Number(value) || 0) + (key === 'more' ? this.step : -this.step);
			next = String(field === 'rpe' ? Math.min(10, Math.max(1, changed)) : Math.max(0, changed));
		} else if (key === '.') next = value.includes('.') ? value : `${value || '0'}.`;
		// The first digit after selecting a cell replaces what was prefilled.
		else next = (this.#fresh ? '' : value) + key;
		this.#fresh = false;
		this.active = { id: row.id, field };
		this.type(row, field, next.slice(0, 6));
	};
	/** To the cell that still needs a number. */
	#ask({ row }: Turn, field: Field) {
		this.active = { id: row.id, field };
		this.#fresh = true;
		document.getElementById(`${field}-${row.id}`)?.focus();
	}
	/** After a typed set: on to the next one's first cell, or to what comes after the last. */
	async focusNext() {
		await tick();
		const cell = document.querySelector<HTMLInputElement>(
			'[data-sets] input:not([readonly], [type="hidden"])'
		);
		(cell ?? document.getElementById('next-step'))?.focus();
	}

	// ---- Logging ----

	#send = (action: string, fields: Record<string, string | number | readonly string[]>) =>
		postAction(`?/${action}&session=${this.session.id}`, {
			workoutSessionId: this.session.id,
			...fields
		});
	/**
	 * Whether it was done. An answer can get lost after the server saved: then the page is read
	 * again, and `done` looks for the change in it.
	 */
	async #wentThrough(result: ActionResult, done: () => boolean) {
		if (!unanswered(result)) return this.#take(result);
		if (!(await refreshQuietly('coach:workout'))) return false;
		await tick();
		return done();
	}
	/** One set's fields, as its form has them. */
	fields = (move: Move, row: SetValues) => ({
		exerciseId: move.exerciseId,
		timed: String(move.timed),
		amount: row.reps,
		load: noLoad(move, row) ? '' : row.load,
		loadMode: row.mode ?? (noLoad(move, row) ? '' : 'plain'),
		kind: row.kind,
		side: row.side ?? '',
		rpe: row.rpe
	});
	#lists(turns: readonly { move: Move; row: Row }[]) {
		const all = turns.map(({ move, row }) => ({ requestId: row.id, ...this.fields(move, row) }));
		const names = Object.keys(all[0]) as (keyof (typeof all)[number])[];
		return Object.fromEntries(names.map((name) => [name, all.map((one) => one[name])]));
	}
	setsOf = (exerciseId: string) =>
		this.session.logged.find((l) => l.exerciseId === exerciseId)?.sets ?? [];

	/** "Log": the next set, or the round with the numbers in it. */
	logNext = () => this.log(this.toLog);

	/** Logs these sets together. `anyway`: also when another screen logged one meanwhile. */
	async log(turns: readonly Turn[], anyway = false): Promise<void> {
		turns = turns.filter(({ row }) => !row.done);
		if (!turns.length || turns.some(({ row }) => row.saving)) return;
		for (const turn of turns) {
			const field = missing(turn.move, turn.row);
			if (field) return this.#ask(turn, field);
		}
		const { round, block } = this;
		const ids = turns.map(({ row }) => row.id);
		for (const { row } of turns) row.saving = true;
		const result = await this.#send('log', {
			loadUnit: this.unit,
			...this.#lists(turns),
			loggedBefore: turns.map(({ move }) =>
				anyway ? '' : String(move.rows.filter((r) => r.done).length)
			)
		});
		const saved = await this.#wentThrough(result, () =>
			ids.every((id) => this.exercises.some((e) => e.rows.some((r) => r.id === id && r.done)))
		);
		for (const { row } of turns) row.saving = false;
		if (result.type === 'failure' && result.status === 409) {
			await refreshQuietly('coach:workout');
			if (!result.data?.elsewhere) return showToast(problem(result, 'This was already saved.'));
			return showToast('Another screen logged a set meanwhile, so nothing was added here.', {
				label: 'Add mine',
				run: async () => {
					await this.log(this.#again(ids), true);
					await refreshQuietly('coach:workout');
				}
			});
		}
		if (!saved) {
			const text = problem(result, "Couldn't log it. Try again.");
			return showToast(
				turns.length > 1 && !unanswered(result) ? `Nothing was logged. ${text}` : text
			);
		}
		// Read again, the page has new rows.
		turns = this.#again(ids);
		const whole = block && block.length > 1 && turns.length > 1 && round && !round.warmup;
		const typedIn = !this.padOpen && !!document.activeElement?.closest('[data-sets]');
		for (const { row } of turns) Object.assign(row, { done: true, version: 1 });
		for (const move of new Set(turns.map((t) => t.move))) fillIn(move, this.unit);
		this.active = null;
		this.#fresh = true;
		await tick();
		// The next round is on screen now, from its top.
		if (whole) window.scrollTo({ top: 0 });
		if (typedIn) void this.focusNext();
		// The rest, or what comes next, is at the bottom.
		else if (this.stand.rest || !this.toLog.length) this.closePad();
		// With no rest, what is next is said now.
		if (!this.stand.rest) this.#sayNext();
		const [{ move, row }] = turns;
		showToast(
			whole
				? `Logged round ${round.number}.`
				: `Logged ${turns.length > 1 ? `${turns.length} sets` : rowText(move, row, this.unit)}.`,
			{ label: 'Undo', run: () => this.#undo(ids) }
		);
	}
	/** These rows as they are now, logged or not. */
	#again = (ids: readonly string[]): Turn[] =>
		this.exercises.flatMap((move) =>
			move.rows.filter((row) => ids.includes(row.id)).map((row) => ({ move, row }))
		);
	/** Takes back what was just logged; its numbers stay in the rows. */
	async #undo(ids: string[]) {
		const result = await this.#send('undo', { id: ids });
		const gone = await this.#wentThrough(
			result,
			() => !this.session.logged.some((l) => l.sets.some((s) => ids.includes(s.id)))
		);
		if (!gone) return showToast(problem(result, "Couldn't undo it. Try again."));
		// A new id: the old one stays the removed set's.
		for (const { row } of this.#again(ids))
			Object.assign(row, { id: crypto.randomUUID(), version: 0, done: false, touched: true });
		await tick();
		await refreshQuietly('coach:workout');
	}

	// ---- The rows ----

	/** One more set, or one more round. */
	addSet(block: readonly Ex[]) {
		for (const move of block) {
			const last = move.rows.findLast((r) => r.kind === 'work');
			const like = {
				...(last ? { load: last.load, reps: last.reps, mode: last.mode } : {}),
				added: true
			};
			for (const side of last?.side ? (['left', 'right'] as const) : [null])
				move.rows.push(blankRow({ ...like, id: crypto.randomUUID(), side }));
		}
	}
	/** Before the sets still to do, as last time's warm-up when there was one. */
	addWarmup(move: Ex) {
		const at = move.rows.findIndex((r) => !r.done);
		const row = blankRow({ id: crypto.randomUUID(), kind: 'warmup', added: true });
		move.rows.splice(at < 0 ? move.rows.length : at, 0, row);
		fillIn(move, this.unit);
		this.active = null;
	}
	/** The sets still to do, one side at a time or both together again. */
	splits = (move: Ex) => move.rows.some((r) => !r.done && r.kind === 'work' && !r.side);
	toggleSides(move: Ex) {
		if (this.splits(move))
			move.rows = move.rows.flatMap((r) =>
				r.done || r.kind === 'warmup' || r.side
					? [r]
					: [
							{ ...r, side: 'left' as const },
							{ ...r, id: crypto.randomUUID(), side: 'right' as const }
						]
			);
		else {
			const names = setLabels(move.rows);
			const number = (i: number) => parseInt(names[i], 10);
			const pair = (i: number) =>
				move.rows.findIndex((r, j) => j !== i && !r.done && r.side && number(j) === number(i));
			move.rows = move.rows.flatMap((r, i) => {
				if (r.done || r.kind === 'warmup' || !r.side) return [r];
				const other = pair(i);
				return other < 0 ? [r] : other < i ? [] : [{ ...r, side: null }];
			});
		}
		this.active = null;
		void closeSheet();
	}

	// ---- One set: correct or remove a logged one, or say more about one to do ----

	moves = $derived<Move[]>([
		...this.session.workout.exercises.map((e) => moveOf(e, this.session.workout.weighted)),
		// Not in the workout any more: its own sets say what it was.
		...this.data.takenOut.map((e) => ({
			exerciseId: e.exerciseId,
			name: e.name,
			timed: e.sets.some((s) => s.durationSec !== null),
			unloaded: e.sets.every((s) => s.loadLb === null || s.loadMode !== null),
			weighted: false
		}))
	]);
	opened = $state<OpenSet | null>(null);
	values = $state<SetValues>(blankRow({}));
	setHref = (exerciseId: string, id: string) =>
		`${this.url}&ex=${encodeURIComponent(exerciseId)}&set=${id}#set`;
	/** Which set the sheet is about, and as it was then: enough to find it after a reload. */
	#aboutSet = ({ exerciseId, id, version }: OpenSet) =>
		[this.unit, exerciseId, id, version].join('/');

	/** A logged set by its id, else a new one of this exercise. */
	#setOf(exerciseId: string, id: string | null): { open: OpenSet; values: SetValues } | null {
		const move = this.moves.find((m) => m.exerciseId === exerciseId);
		if (!move) return null;
		const sets = this.setsOf(exerciseId);
		const at = sets.findIndex((s) => s.id === id);
		if (at >= 0) {
			const row = loggedRow(sets[at], this.unit);
			const label = setLabels(sets)[at];
			return {
				open: { ...move, id: row.id, version: row.version, done: true, label, row: null },
				values: row
			};
		}
		const latest = sets.at(-1);
		return {
			open: { ...move, id: this.data.requestId, version: 0, done: false, label: '', row: null },
			values: blankRow({
				mode: latest?.loadMode ?? null,
				load: latest ? typed(latest, this.unit).load : ''
			})
		};
	}
	/** A set to do is changed in its row as it is typed; a logged one only when it is saved. */
	#rowOf(move: Ex, row: Row) {
		const label = setLabels(move.rows)[move.rows.indexOf(row)];
		const { id, version, done } = row;
		return { open: { ...move, id, version, done, label, row }, values: done ? { ...row } : row };
	}
	#showSet(found: { open: OpenSet; values: SetValues }) {
		({ open: this.opened, values: this.values } = found);
		this.closePad();
		void openSheet('set', this.#aboutSet(found.open));
	}
	openRow = (event: MouseEvent, move: Ex, row: Row) => {
		event.preventDefault();
		this.#showSet(this.#rowOf(move, row));
	};
	openLogged = (event: MouseEvent, exerciseId: string, id: string) => {
		event.preventDefault();
		const found = this.#setOf(exerciseId, id);
		if (!found) return;
		if (id === 'new') found.open.id = crypto.randomUUID();
		this.#showSet(found);
	};
	/** The set asked for in the address (`?set=`), without JavaScript. */
	openAsked() {
		const id = page.url.searchParams.get('set');
		const of = this.data.correcting?.exerciseId ?? page.url.searchParams.get('ex') ?? '';
		const found = id ? this.#setOf(of, id) : null;
		if (found) ({ open: this.opened, values: this.values } = found);
	}
	/** The sheet is open again after a reload or Forward. */
	reopenSet(about: string | undefined) {
		if (!about || (this.opened && about === this.#aboutSet(this.opened))) return;
		const [, exerciseId, id] = about.split('/');
		const move = this.exercises.find((e) => e.exerciseId === exerciseId);
		const row = move?.rows.find((r) => !r.done && r.id === id);
		const found = move && row ? this.#rowOf(move, row) : this.#setOf(exerciseId, id);
		if (found && !found.open.done) found.open.id = id;
		// Changed, saved or removed since, or the units were: what is saved now wins.
		if (!found || this.#aboutSet(found.open) !== about) return void closeSheet();
		({ open: this.opened, values: this.values } = found);
	}

	async saveSet(event: SubmitEvent) {
		event.preventDefault();
		const { opened, values } = this;
		if (!opened || this.busy) return;
		const { row, id, version, done, exerciseId } = opened;
		if (row && !row.done) {
			row.touched = true;
			await closeSheet();
			return this.log(this.#again([row.id]));
		}
		this.busy = true;
		const saved = rowText(opened, values, this.unit);
		const result = await this.#send(done ? 'correct' : 'log', {
			loadUnit: this.unit,
			...this.fields(opened, values),
			...(done ? { id, version } : { requestId: id, loggedBefore: this.setsOf(exerciseId).length })
		});
		const wasSaved = await this.#wentThrough(result, () => {
			const now = this.setsOf(exerciseId).find((s) => s.id === id);
			return (
				!!now &&
				now.version > version &&
				rowText(opened, loggedRow(now, this.unit), this.unit) === saved
			);
		});
		this.busy = false;
		if (result.type === 'failure' && result.status === 409) {
			await refreshQuietly('coach:workout');
			const now = this.#setOf(exerciseId, done ? id : null);
			if (now && done) this.#showSet(now);
			else await closeSheet();
			return showToast(
				result.data?.elsewhere
					? 'This exercise already got a set somewhere else. Check it before adding another.'
					: problem(result, 'This set changed. Check it.')
			);
		}
		if (!wasSaved) return showToast(problem(result, "Couldn't save the set. Try again."));
		await closeSheet();
		await refreshQuietly('coach:workout');
		showToast(done ? `Corrected: ${saved}.` : `Added ${saved}.`);
	}
	async removeSet(event: SubmitEvent) {
		event.preventDefault();
		if (!this.opened || this.busy) return;
		const { id, row, exerciseId } = this.opened;
		if (row && !row.done) {
			const move = this.exercises.find((e) => e.exerciseId === exerciseId);
			if (move) move.rows = move.rows.filter((r) => r.id !== id);
			this.active = null;
			return closeSheet();
		}
		this.busy = true;
		const there = () => this.setsOf(exerciseId).some((s) => s.id === id);
		const removed = rowText(this.opened, this.values, this.unit);
		const result = await this.#send('removeSet', { id });
		const gone = await this.#wentThrough(result, () => !there());
		this.busy = false;
		if (!gone) return showToast(problem(result, "Couldn't remove the set. Try again."));
		await closeSheet();
		await refreshQuietly('coach:workout');
		showToast(`Removed ${removed}.`, {
			label: 'Undo',
			run: async () => {
				const back = await this.#send('restoreSet', { id });
				if (!(await this.#wentThrough(back, there)))
					return showToast(problem(back, "Couldn't bring the set back. Try again."));
				await refreshQuietly('coach:workout');
			}
		});
	}

	// ---- The workout: its exercises, finish, reopen, remove ----

	/** Swaps, adds, removes, pairs or parts exercises: the fields of the form that was sent. */
	async edit(event: SubmitEvent) {
		event.preventDefault();
		if (this.busy) return;
		this.busy = true;
		try {
			const form = new FormData(event.currentTarget as HTMLFormElement);
			const fields = Object.fromEntries(
				[...new Set(form.keys())].map((key) => [key, form.getAll(key).map(String)])
			);
			const result = await this.#send('edit', fields);
			const changed = () => this.session.version > Number(fields.version[0]);
			if (!(await this.#wentThrough(result, changed))) {
				if (result.type === 'failure' && result.status === 409)
					await refreshQuietly('coach:workout');
				return showToast(problem(result, "Couldn't change the workout. Try again."));
			}
			await closeSheet();
			const [op] = fields.op;
			if (op === 'swap' && this.pickedId === fields.from[0]) this.pickedId = fields.to[0];
			// Done another way now, so what stood in its sets doesn't fit any more.
			if (op === 'lowering') delete this.#drafts[fields.exerciseId[0]];
			await refreshQuietly('coach:workout');
		} finally {
			this.busy = false;
		}
	}
	setCount = $derived(
		this.session.finishedAt
			? this.session.logged.reduce((sum, l) => sum + l.sets.length, 0)
			: this.exercises.reduce((sum, e) => sum + e.rows.filter((r) => r.done).length, 0) +
					this.data.takenOut.reduce((sum, e) => sum + e.sets.length, 0)
	);
	toDo = $derived(
		this.exercises.reduce(
			(sum, e) => sum + workingSets(e.rows.filter((r) => !r.done && !r.added)),
			0
		)
	);
	async change(event: SubmitEvent, action: 'finish' | 'reopen' | 'remove') {
		event.preventDefault();
		if (this.busy) return;
		this.busy = true;
		const { id, workout } = this.session;
		const restorable = this.setCount > 0;
		const result = await this.#send(action, {});
		// A removed workout has no page to read again: removing it once more tells.
		const changed =
			action === 'remove'
				? result.type === 'success'
				: await this.#wentThrough(
						result,
						() => !!this.session.finishedAt === (action === 'finish')
					);
		this.busy = false;
		if (!changed) return showToast(problem(result, "Couldn't change the workout. Try again."));
		if (action === 'remove') {
			await goto('/train', { refreshAll: true });
			const undo = async () => {
				const back = await postAction('/train/workout?/restore', { workoutSessionId: id });
				if (back.type !== 'success')
					return showToast(problem(back, "Couldn't bring the workout back. Try again."));
				await goto(`/train/workout?session=${id}`, { refreshAll: true });
			};
			return showToast(
				`Removed ${workout.title}.`,
				restorable ? { label: 'Undo', run: undo } : undefined
			);
		}
		await closeSheet();
		await refreshQuietly('all');
		window.scrollTo({ top: 0 });
	}

	/** Last time's set that a row repeats. */
	before = (move: Ex, row: Row) => lastTime(move.rows, move.previous)[move.rows.indexOf(row)];
}
