<script lang="ts">
	import { goto } from '$app/navigation';
	import type { ActionResult } from '$app/forms';
	import { page } from '$app/state';
	import { onMount, tick, untrack } from 'svelte';
	import {
		ArrowDownToLine,
		ArrowLeftRight,
		BookOpen,
		Check,
		ChevronDown,
		Dumbbell,
		Ellipsis,
		Link,
		Link2Off,
		Plus,
		Search,
		SplitSquareHorizontal,
		Timer,
		Trash2,
		X
	} from '@lucide/svelte';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { validCues } from '#lib/fitness/cues.js';
	import ClipGuide from '#lib/fitness/ClipGuide.svelte';
	import Instructions from '#lib/fitness/Instructions.svelte';
	import PhotoPair from '#lib/fitness/PhotoPair.svelte';
	import Keypad from '#lib/fitness/Keypad.svelte';
	import { aimMode, howText, loadAim, setsText } from '#lib/fitness/aim.js';
	import StopNote from '#lib/fitness/StopNote.svelte';
	import { areaLabel, dose, restLabel } from '#lib/fitness/labels.js';
	import LoggedSets from '#lib/fitness/LoggedSets.svelte';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import SetFields, { type SetValues } from '#lib/fitness/SetFields.svelte';
	import { lastTime, loadText, longAgo, setLabels, setText, workingSets, type SetNumbers } from '#lib/fitness/sets.js';
	import { fromLb, loadIn, loadUnitName } from '#lib/fitness/units.js';
	import { dayLabel } from '#lib/dates.js';
	import { workoutWhen } from '#lib/fitness/when.js';
	import CueToggle from '#lib/cues/CueToggle.svelte';
	import { say } from '#lib/cues/speaker.svelte.js';
	import { cueText } from '#lib/cues/templates.js';
	import { postAction, unanswered } from '#lib/ui/action.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, openSheet, sheetAbout } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * A workout (StSession, StRest, StDone): one move at a time with its clip and cues, the set
	 * table and, for touch, a number keypad; a mouse and keyboard type into the cells. Without
	 * JavaScript the move strip is links (`?ex=`), the cells are
	 * plain inputs and each tick posts its set.
	 */
	let { data, form }: PageProps = $props();

	/** A logged set, or one to do. `rpe` is the owner's own rating: always blank until they give one. */
	type Row = SetValues & {
		/** Sent with the set, and its id once it is logged. */
		id: string;
		version: number;
		/** Added here, on top of the plan's sets. */
		added: boolean;
		done: boolean;
		saving: boolean;
	};
	type Planned = (typeof data.exercises)[number]['planned'];
	type Move = { exerciseId: string; name: string; timed: boolean; unloaded: boolean };
	type Ex = Move & {
		areas: readonly string[];
		restSec: number;
		/** The range, for the spoken cues, and today's own target with why. */
		target: string;
		plan: Planned;
		superset: number | null;
		lastDone: string | undefined;
		previous: readonly SetNumbers[];
		/** Index into data.exercises. */
		guide: number;
		rows: Row[];
	};

	// Loads show and are typed in the plan's unit.
	const unit = $derived(data.plan.units);
	// The workout's own data. Deriveds keep their reference when only the layout reloads (the
	// minute refresh), so the rows below are rebuilt only when this page's data really changes.
	const source = $derived(data.exercises);
	const extraId = $derived(data.extra);
	const workoutUrl = $derived(`/train/workout?session=${data.session.id}`);
	const actionUrl = (action: string) => `?/${action}&session=${data.session.id}`;

	const typed = (set: SetNumbers): Omit<SetValues, 'rpe'> => ({
		kind: set.kind,
		side: set.side,
		mode: set.loadMode,
		load: String(loadIn(set, unit) ?? ''),
		reps: String(set.durationSec ?? set.reps ?? '')
	});
	const logged = (set: SetNumbers & { id: string; version: number; rpe: number | null }): Row => ({
		...typed(set),
		rpe: String(set.rpe ?? ''),
		id: set.id,
		version: set.version,
		added: false,
		done: true,
		saving: false
	});

	/**
	 * What was typed and not logged yet, by exercise. Kept for this tab, so a reload or Back loses
	 * nothing, and a set whose answer got lost is sent again under the same id.
	 */
	let drafts: Record<string, Row[]> = {};

	// The same initial state on the server and in the browser: logged sets first, then the rest
	// of the plan, prefilled with today's target. Without one, nothing is logged yet and the
	// numbers stay blank: the first ones have to be real.
	function initial(): Ex[] {
		return source.map((e, guide) => {
			const { exerciseId, prescription, sets } = e.planned;
			const done = e.logged.map(logged);
			const draft = (id: string, side: Row['side'], added = false): Row => ({
				kind: 'work', side, mode: null, load: '', reps: '', rpe: '', id, version: 0, added, done: false, saving: false
			});
			const kept = (drafts[exerciseId] ?? []).filter((d) => !done.some((r) => r.id === d.id));
			// Sets logged in another tab take the place of the first ones still to do here.
			let planned = kept.filter((r) => !r.added);
			while (planned.length && workingSets([...done, ...planned]) > sets) planned = planned.slice(1);
			const pending = kept.filter((r) => r.added || planned.includes(r));

			// One side at a time, when that's how it was done today or last time.
			const pattern = done.some((r) => r.kind === 'work') ? done : e.previous;
			const work = pattern.filter((r) => r.kind === 'work');
			const eachSide = work.length > 0 && work.every((r) => r.side);
			const sideOf = (side: 'left' | 'right') => [...done, ...pending].filter((r) => r.kind === 'work' && r.side === side).length;
			let next = 0;
			const fresh: Row[] = [];
			const add = (side: Row['side'], added = false) => {
				const row = draft(e.requestIds[next++] ?? crypto.randomUUID(), side, added);
				fresh.push(row);
				pending.push(row);
			};
			if (eachSide && sideOf('left') !== sideOf('right')) add(sideOf('left') > sideOf('right') ? 'right' : 'left');
			while (workingSets([...done, ...pending]) < sets) {
				if (eachSide) add('left');
				add(eachSide ? 'right' : null);
			}
			if (exerciseId === extraId && !kept.length) add(null, true);

			const rows = [...done, ...pending];
			const before = lastTime(rows, e.previous);
			const latest = [...e.previous, ...e.logged].findLast((r) => r.kind === 'work' && r.loadLb !== null);
			const { aim } = e.planned;
			const names = setLabels(rows);
			for (const row of fresh) {
				if (aim) {
					const nth = (parseInt(names[rows.indexOf(row)], 10) || 1) - 1;
					const now = e.logged.findLast((r) => r.kind === 'work' && r.loadLb !== null);
					const mode = now ? now.loadMode : aimMode(e.planned, e.guide?.equipment ?? []);
					// Today's own weight goes on. One weight up or down is only known once it is typed.
					const load = now ? typed(now).load : aim.loadLb === null || aim.step ? '' : String(fromLb(Math.abs(aim.loadLb), unit));
					Object.assign(row, { reps: String(aim.amounts[nth] ?? aim.amounts.at(-1) ?? ''), load, mode });
					continue;
				}
				const same = before[rows.indexOf(row)] ?? latest;
				// Last time was another way of doing it, or never: the first number has to be real.
				const first = !!e.planned.basis;
				Object.assign(row, {
					reps: first ? '' : String((before[rows.indexOf(row)] && typed(before[rows.indexOf(row)]!).reps) || ''),
					load: (same && typed(same).load) || (latest && latest.loadMode === same?.loadMode ? typed(latest).load : ''),
					mode: same?.loadMode ?? null
				});
			}
			return {
				exerciseId,
				name: e.planned.name,
				areas: e.planned.primaryAreas,
				restSec: e.planned.restSec,
				target: dose(prescription),
				plan: e.planned,
				superset: e.planned.superset,
				lastDone: e.lastDone,
				previous: e.previous,
				timed: prescription.kind === 'seconds',
				unloaded: unloaded(e.planned),
				guide,
				rows
			};
		});
	}
	const unloaded = (planned: { prescriptionRule: string }) =>
		planned.prescriptionRule === 'unloaded' || planned.prescriptionRule === 'isometric';

	let exercises = $state<Ex[]>(initial());
	const startedAt = $derived(Date.parse(data.session.startedAt));
	let now = $state<number | null>(null);
	let resting = $state<{ endsAt: number; total: number } | null>(null);
	let mounted = $state(false);
	$effect.pre(() => {
		exercises = initial();
	});
	const storeKey = $derived(`coach:workout:${data.session.id}`);
	type Stored = { unit: string; picked: string | null; resting: typeof resting; drafts: typeof drafts };
	onMount(() => {
		mounted = true;
		try {
			if (data.session.finishedAt) return sessionStorage.removeItem(storeKey);
			const stored = JSON.parse(sessionStorage.getItem(storeKey) ?? 'null') as Stored | null;
			if (stored?.unit !== unit) return;
			drafts = stored.drafts;
			exercises = initial();
			if (stored.resting && stored.resting.endsAt > Date.now()) resting = stored.resting;
			if (!page.url.searchParams.has('ex') && exercises.some((e) => e.exerciseId === stored.picked)) pickedId = stored.picked;
		} catch {
			// Storage is off or was changed by hand: the page starts from what is logged.
		}
	});
	$effect(() => {
		if (!mounted || data.session.finishedAt) return;
		drafts = Object.fromEntries(
			exercises.map((e) => [e.exerciseId, e.rows.filter((r) => !r.done).map((r) => ({ ...r, saving: false }))])
		);
		try {
			sessionStorage.setItem(storeKey, JSON.stringify({ unit, picked: pickedId, resting, drafts } satisfies Stored));
		} catch {
			// Without storage a reload starts from what is logged.
		}
	});
	$effect(() => {
		if (data.session.finishedAt) return;
		now = Date.now();
		const id = setInterval(() => (now = Date.now()), 500);
		return () => clearInterval(id);
	});

	const elapsed = $derived(Math.max(0, Math.floor(((now ?? startedAt) - startedAt) / 1000)));
	const clock = (s: number) =>
		s >= 3600
			? `${Math.floor(s / 3600)}:${String(Math.floor((s % 3600) / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`
			: `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
	const restLeft = $derived(resting && now !== null ? Math.max(0, Math.ceil((resting.endsAt - now) / 1000)) : 0);
	$effect(() => {
		if (resting && restLeft === 0) {
			// Spoken cue (off unless the owner turned cues on): the next set of the move on screen.
			const due = resting.endsAt;
			resting = null;
			untrack(() => sayNextSet(due, true));
		}
	});

	// ---- Spoken cues: templates with slots from the plan and this session only ----
	function sayNextSet(due = Date.now(), afterRest = false) {
		if (!ex || nextRow < 0) return;
		const slots = { exercise: ex.name, n: parseInt(labels[nextRow], 10) || nextRow + 1, total: workingSets(ex.rows), dose: ex.target };
		const text = [afterRest ? cueText('restDone', slots) : null, cueText('nextSet', slots)].filter(Boolean).join(' ');
		say(afterRest ? 'restDone' : 'nextSet', text || null, due);
	}
	function sayNextExercise() {
		const move = nextMove >= 0 ? exercises[nextMove] : null;
		if (!move) return;
		say('nextExercise', cueText('nextExercise', { exercise: move.name, sets: move.rows.filter((r) => !r.done).length, dose: move.target }));
	}

	// ---- Which move is on screen ----
	// The next unfinished move, unless one was picked (`?ex=` without JavaScript, a tap with it).
	const current = $derived(exercises.findIndex((e) => e.rows.some((r) => !r.done)));
	// The move on screen stays put when its last set is logged; Next or the strip moves on.
	let pickedId = $state<string | null>(untrack(() => page.url.searchParams.get('ex') ?? exercises[current]?.exerciseId ?? null));
	const focusId = $derived(pickedId ?? page.url.searchParams.get('ex'));
	const focus = $derived.by(() => {
		const at = exercises.findIndex((e) => e.exerciseId === focusId);
		return Math.max(0, at >= 0 ? at : current);
	});
	const ex = $derived(exercises[focus] ?? null);
	const nextRow = $derived(ex ? ex.rows.findIndex((r) => !r.done) : -1);
	const labels = $derived(ex ? setLabels(ex.rows) : []);
	const before = $derived(ex ? lastTime(ex.rows, ex.previous) : []);
	/** What the page calls a row: "Set 2, left side", "Warm-up". */
	const rowName = (row: Row, label: string) =>
		`${row.kind === 'warmup' ? 'Warm-up' : `Set ${parseInt(label, 10)}`}${row.side ? `, ${row.side} side` : ''}`;
	const partners = $derived(ex ? exercises.filter((e) => e.superset && e.superset === ex.superset && e !== ex) : []);
	const gap = $derived(ex ? longAgo(ex.lastDone, now ?? startedAt) : null);
	const nextMove = $derived(exercises.findIndex((e, i) => i !== focus && e.rows.some((r) => !r.done)));
	function pick(event: MouseEvent, index: number) {
		event.preventDefault();
		pickedId = exercises[index].exerciseId;
		active = null;
		window.scrollTo({ top: 0 });
		// Picked with the keyboard: carry on typing in the new move's first set.
		if (!pointer) void focusNext();
	}

	// ---- Entering a set: the keypad for touch, typing for a mouse and keyboard ----
	type Field = 'reps' | 'load' | 'rpe';
	let active = $state<{ row: number; field: Field } | null>(null);
	const target = $derived.by(() => {
		if (!ex) return null;
		if (active && ex.rows[active.row] && !ex.rows[active.row].done) return active;
		return nextRow >= 0 ? { row: nextRow, field: 'reps' as Field } : null;
	});
	let padOpen = $state(false);
	let padHeight = $state(0);
	/** The keypad is up: the clip shrinks beside the name so the sets stay in view. */
	const entering = $derived(padOpen && !!target);
	let table = $state<HTMLElement>();
	/** What last touched the page: a tablet can have a mouse, a laptop a touchscreen. */
	let pointer = '';
	function enter(input: HTMLInputElement, row: number, field: Field) {
		if (!ex || ex.rows[row].done) return;
		select(row, field);
		padOpen = pointer ? pointer !== 'mouse' : matchMedia('(pointer: coarse)').matches;
		// Selecting also focuses, which would pull a quick Tab back.
		if (!padOpen) requestAnimationFrame(() => document.activeElement === input && input.select());
	}
	function closePad() {
		padOpen = false;
		if (document.activeElement instanceof HTMLInputElement) document.activeElement.blur();
	}
	// The row being filled in stays above the keypad, with the set before it when both fit.
	$effect(() => {
		if (!entering || !target || !padHeight) return;
		const { row } = target;
		void tick().then(() => {
			const rows = table?.querySelectorAll('[data-set]');
			const current = rows?.[row]?.getBoundingClientRect();
			if (!rows || !current) return;
			const pad = document.querySelector('.pc-keypad')?.getBoundingClientRect();
			const sideways = !!pad && pad.left > current.left;
			const bottom = (sideways || !pad ? innerHeight : pad.top) - 12;
			const top = 56 + 8;
			const first = (rows[row - 1] ?? rows[row]).getBoundingClientRect().top;
			const by = first < top ? first - top : Math.max(0, current.bottom - bottom);
			if (by) window.scrollBy({ top: by });
		});
	});
	const fieldName = (field: Field) =>
		field === 'load' ? `Load (${unit})` : field === 'rpe' ? 'RPE' : ex?.timed ? 'Seconds' : 'Reps';
	const hint = $derived.by(() => {
		if (!ex || !target) return '';
		if (target.field === 'rpe') return ' · optional, 1 to 10';
		return ex.plan.aim ? " · today's target" : before[target.row] ? ' · prefilled from last time' : '';
	});
	/** What − and + change the selected cell by. */
	const step = $derived(target?.field === 'rpe' ? 0.5 : 1);
	function press(key: string) {
		if (!ex || !target) return;
		const row = ex.rows[target.row];
		const value = row[target.field];
		let next = value;
		if (key === 'back') next = value.slice(0, -1);
		else if (key === 'clear') next = '';
		else if (key === 'more' || key === 'less') {
			const changed = (Number(value) || 0) + (key === 'more' ? step : -step);
			next = String(target.field === 'rpe' ? Math.min(10, Math.max(1, changed)) : Math.max(0, changed));
		}
		else if (key === '.') next = value.includes('.') ? value : `${value || '0'}.`;
		// The first digit after selecting a cell replaces its prefilled value.
		else next = (fresh ? '' : value) + key;
		fresh = false;
		row[target.field] = next.slice(0, 6);
	}
	let fresh = $state(true);
	function select(row: number, field: Field) {
		active = { row, field };
		fresh = true;
	}
	function go() {
		if (!ex || !target) return;
		const formEl = document.getElementById(`set-${ex.rows[target.row].id}`) as HTMLFormElement | null;
		formEl?.requestSubmit();
	}
	/** After a typed set: on to the next set's first field, or to what comes after the last one. */
	async function focusNext() {
		await tick();
		const cell = table?.querySelector<HTMLInputElement>('input:not([readonly], [type="hidden"])');
		(cell ?? document.getElementById('next-move') ?? document.getElementById('finish'))?.focus();
	}

	// ---- Logging ----
	/**
	 * Whether it was done. An answer can get lost after the server saved: then the page is read again,
	 * and `done` looks for the change in it.
	 */
	async function wentThrough(result: ActionResult, done: () => boolean) {
		if (!unanswered(result)) return result.type === 'success';
		if (!(await refreshQuietly('coach:workout'))) return false;
		await tick();
		return done();
	}
	const problem = (result: ActionResult, fallback: string) => {
		if (unanswered(result)) return "Not confirmed: it may be saved already. Try again, it won't be done twice.";
		const message = result.type === 'failure' ? result.data?.message : null;
		return typeof message === 'string' ? message : fallback;
	};
	const setPayload = (move: Move, row: SetValues) => ({
		workoutSessionId: data.session.id,
		exerciseId: move.exerciseId,
		[move.timed ? 'durationSec' : 'reps']: row.reps,
		load: move.unloaded && !row.mode ? '' : row.load,
		loadUnit: unit,
		loadMode: row.mode ?? (move.unloaded ? '' : 'plain'),
		kind: row.kind,
		side: row.side ?? '',
		rpe: row.rpe
	});
	const rowText = (move: Move, row: SetValues) => {
		const load = move.unloaded && !row.mode ? '' : row.load.trim().replace(',', '.');
		const amount = `${row.reps} ${move.timed ? 's' : row.reps === '1' ? 'rep' : 'reps'}`;
		const how = row.mode === 'added' ? ` with ${load} ${unit} added` : row.mode === 'assisted' ? ` with ${load} ${unit} of help` : ` at ${load} ${unit}`;
		return `${amount}${load ? how : ''}${row.rpe ? `, RPE ${row.rpe}` : ''}`;
	};

	async function log(event: SubmitEvent, move: Ex, row: Row) {
		event.preventDefault();
		await logRow(move, row);
	}
	/** `anyway`: also when another tab logged a set of this exercise meanwhile. */
	async function logRow(move: Ex, row: Row, anyway = false): Promise<void> {
		if (row.saving || row.done) return;
		row.saving = true;
		const result = await postAction(actionUrl('log'), {
			requestId: row.id,
			...setPayload(move, row),
			...(anyway ? {} : { loggedBefore: move.rows.filter((r) => r.done).length })
		});
		const saved = await wentThrough(result, () => setsOf(move.exerciseId).some((s) => s.id === row.id));
		row.saving = false;
		if (result.type === 'failure' && result.status === 409) {
			const mine = { ...row };
			await refreshQuietly('coach:workout');
			if (!result.data?.elsewhere) return showToast(problem(result, 'This set was already saved.'));
			return showToast('This exercise already got a set somewhere else, so yours wasn\'t added.', {
				label: 'Add mine',
				run: async () => {
					const same = exercises.find((e) => e.exerciseId === move.exerciseId);
					if (!same) return;
					await logRow(same, mine, true);
					await refreshQuietly('coach:workout');
				}
			});
		}
		if (!saved) return showToast(problem(result, "Couldn't log set. Try again."));
		// Read again, the page has new rows.
		move = exercises.find((e) => e.exerciseId === move.exerciseId) ?? move;
		row = move.rows.find((r) => r.id === row.id) ?? row;
		const typedIn = !padOpen && !!table?.contains(document.activeElement);
		row.done = true;
		row.version = 1;
		active = null;
		fresh = true;
		const left = move.rows.some((r) => !r.done);
		// A superset goes on to its next move, resting after the round's last one.
		const next = inSuperset(move);
		// The other side of the same set follows without a rest.
		const at = move.rows.indexOf(row);
		const names = setLabels(move.rows);
		const otherSide = !!row.side && move.rows.some((r, i) => !r.done && i > at && r.side && r.side !== row.side && parseInt(names[i], 10) === parseInt(names[at], 10));
		if (next && !otherSide) pickedId = next.exerciseId;
		const rest = !otherSide && (!next || exercises.indexOf(next) <= exercises.indexOf(move)) ? move.restSec : 0;
		if (rest && !data.session.loggedAt) startRest(rest);
		await tick();
		if (typedIn) void focusNext();
		else if (nextRow < 0) closePad();
		// The move's last set: say what's next. With no rest, the next set is said now.
		if (!left && !next) sayNextExercise();
		else if (!rest) sayNextSet();
		showToast(`Logged ${rowText(move, row)}.`, { label: 'Undo', run: () => unlog(move.exerciseId, row.id) });
	}
	/** Takes a set just logged back to its row, with what was typed. */
	async function unlog(exerciseId: string, id: string) {
		const result = await postAction(actionUrl('removeSet'), { workoutSessionId: data.session.id, id });
		if (!(await wentThrough(result, () => !setsOf(exerciseId).some((s) => s.id === id)))) return showToast(problem(result, "Couldn't undo it. Try again."));
		const row = exercises.flatMap((e) => e.rows).find((r) => r.id === id);
		// A new id: the old one stays the removed set's.
		if (row) Object.assign(row, { id: crypto.randomUUID(), version: 0, done: false });
		resting = null;
		await tick();
		await refreshQuietly('coach:workout');
	}
	/** The next move of this one's superset with a set still to do: after it, then from its first. */
	function inSuperset(move: Ex) {
		if (!move.superset) return null;
		const at = exercises.indexOf(move);
		const open = exercises.filter((e) => e !== move && e.superset === move.superset && e.rows.some((r) => !r.done));
		return open.find((e) => exercises.indexOf(e) > at) ?? open[0] ?? null;
	}
	function startRest(seconds: number) {
		now = Date.now();
		resting = { endsAt: now + seconds * 1000, total: seconds };
	}

	const blank = (over: Partial<Row>): Row => ({
		kind: 'work', side: null, mode: null, load: '', reps: '', rpe: '',
		id: crypto.randomUUID(), version: 0, added: true, done: false, saving: false,
		...over
	});
	function addSet(move: Ex) {
		const last = move.rows.findLast((r) => r.kind === 'work');
		const like = last ? { load: last.load, reps: last.reps, mode: last.mode } : {};
		if (last?.side) move.rows.push(blank({ ...like, side: 'left' }), blank({ ...like, side: 'right' }));
		else move.rows.push(blank(like));
	}
	/** Before the sets still to do, as last time's warm-up when there was one. */
	function addWarmup(move: Ex) {
		const row = blank({ kind: 'warmup' });
		const at = move.rows.findIndex((r) => !r.done);
		move.rows.splice(at < 0 ? move.rows.length : at, 0, row);
		const same = lastTime(move.rows, move.previous)[at < 0 ? move.rows.length - 1 : at];
		if (same) Object.assign(move.rows[at < 0 ? move.rows.length - 1 : at], typed(same), { side: null });
		active = null;
	}
	/** The sets still to do, one side at a time or both together again. */
	const splits = (move: Ex) => move.rows.some((r) => !r.done && r.kind === 'work' && !r.side);
	function toggleSides(move: Ex) {
		if (splits(move))
			move.rows = move.rows.flatMap((r) =>
				r.done || r.kind === 'warmup' || r.side ? [r] : [{ ...r, side: 'left' as const }, blank({ ...r, id: crypto.randomUUID(), side: 'right' })]
			);
		else {
			const names = setLabels(move.rows);
			const pair = (i: number) => move.rows.findIndex((r, j) => j !== i && !r.done && r.side && parseInt(names[j], 10) === parseInt(names[i], 10));
			move.rows = move.rows.flatMap((r, i) => {
				if (r.done || r.kind === 'warmup' || !r.side) return [r];
				const other = pair(i);
				return other < 0 ? [r] : other < i ? [] : [{ ...r, side: null }];
			});
		}
		active = null;
		void closeSheet();
	}

	// ---- One set: correct or remove a logged one, or say more about one still to do ----
	type Open = Move & { id: string; version: number; done: boolean; name: string; label: string; row: Row | null };
	const moves = $derived<Move[]>([
		...data.session.workout.exercises.map((e) => ({
			exerciseId: e.exerciseId,
			name: e.name,
			timed: e.prescription.kind === 'seconds',
			unloaded: unloaded(e)
		})),
		// Not in the workout any more: its own sets say what it was.
		...data.takenOut.map((e) => ({
			exerciseId: e.exerciseId,
			name: e.name,
			timed: e.sets.some((s) => s.durationSec !== null),
			unloaded: e.sets.every((s) => s.loadLb === null || s.loadMode !== null)
		}))
	]);
	const setsOf = (exerciseId: string) => data.session.logged.find((l) => l.exerciseId === exerciseId)?.sets ?? [];
	/** A logged set by its id, else a new one of this exercise. */
	function setOf(exerciseId: string, id: string | null): { open: Open; values: SetValues } | null {
		const move = moves.find((m) => m.exerciseId === exerciseId);
		if (!move) return null;
		const sets = setsOf(exerciseId);
		const at = sets.findIndex((s) => s.id === id);
		if (at >= 0) {
			const row = logged(sets[at]);
			return { open: { ...move, id: row.id, version: row.version, done: true, label: setLabels(sets)[at], row: null }, values: row };
		}
		const latest = sets.at(-1);
		return {
			open: { ...move, id: data.requestId, version: 0, done: false, label: '', row: null },
			values: { kind: 'work', side: null, mode: latest?.loadMode ?? null, load: latest ? typed(latest).load : '', reps: '', rpe: '' }
		};
	}
	const asked = untrack(() => {
		const id = page.url.searchParams.get('set');
		return id ? setOf(data.correcting?.exerciseId ?? page.url.searchParams.get('ex') ?? '', id) : null;
	});
	let opened = $state<Open | null>(asked?.open ?? null);
	let values = $state<SetValues>(asked?.values ?? { kind: 'work', side: null, mode: null, load: '', reps: '', rpe: '' });
	function show(found: ReturnType<typeof setOf>) {
		if (!found) return;
		opened = found.open;
		values = found.values;
		closePad();
		void openSheet('set', aboutSet(found.open));
	}
	const setHref = (exerciseId: string, id: string) => `${workoutUrl}&ex=${encodeURIComponent(exerciseId)}&set=${id}#set`;
	function openLogged(event: MouseEvent, exerciseId: string, id: string) {
		event.preventDefault();
		const found = setOf(exerciseId, id);
		if (found && id === 'new') found.open.id = crypto.randomUUID();
		show(found);
	}
	/** A set to do is changed in its row as it is typed; a logged one only when it is saved. */
	const rowOf = (move: Ex, row: Row, label: string) => ({ open: { ...move, id: row.id, version: row.version, done: row.done, label, row }, values: row.done ? { ...row } : row });
	function openRow(event: MouseEvent, move: Ex, row: Row, label: string) {
		event.preventDefault();
		show(rowOf(move, row, label));
	}
	/** Which set the sheet is about, and as it was then: enough to find it again after a reload. */
	const aboutSet = ({ exerciseId, id, version }: Open) => [unit, exerciseId, id, version].join('/');
	const about = $derived(sheetAbout('set'));
	$effect(() => {
		const now = about;
		untrack(() => {
			if (!now || (opened && now === aboutSet(opened))) return;
			const [, exerciseId, id] = now.split('/');
			const move = exercises.find((e) => e.exerciseId === exerciseId);
			const row = move?.rows.find((r) => !r.done && r.id === id);
			const found = move && row ? rowOf(move, row, setLabels(move.rows)[move.rows.indexOf(row)]) : setOf(exerciseId, id);
			if (found && !found.open.done) found.open.id = id;
			// Changed, saved or removed since, or the units were: what is saved now wins.
			if (!found || aboutSet(found.open) !== now) return void closeSheet();
			({ open: opened, values } = found);
		});
	});
	const setTitle = $derived(
		opened ? (opened.label ? `${values.kind === 'warmup' ? 'Warm-up' : `Set ${parseInt(opened.label, 10) || ''}`.trim()} · ${opened.name}` : `Add a set · ${opened.name}`) : 'Set'
	);
	let busy = $state(false);
	async function saveSet(event: SubmitEvent) {
		event.preventDefault();
		if (!opened || busy) return;
		const { row, id, version, done, exerciseId } = opened;
		if (row && !row.done) {
			const move = exercises.find((e) => e.exerciseId === exerciseId);
			await closeSheet();
			if (move) await logRow(move, row);
			return;
		}
		busy = true;
		const result = await postAction(actionUrl(done ? 'correct' : 'log'), {
			...setPayload(opened, values),
			...(done ? { id, version } : { requestId: id, loggedBefore: setsOf(exerciseId).length })
		});
		const saved = rowText(opened, values);
		const wasSaved = await wentThrough(result, () => {
			const now = setsOf(exerciseId).find((s) => s.id === id);
			return !!now && now.version > version && rowText(moves.find((m) => m.exerciseId === exerciseId)!, logged(now)) === saved;
		});
		busy = false;
		if (result.type === 'failure' && result.status === 409) {
			await refreshQuietly('coach:workout');
			const now = setOf(exerciseId, done ? id : null);
			if (now && done) show(now);
			else await closeSheet();
			return showToast(result.data?.elsewhere ? 'This exercise already got a set somewhere else. Check it before adding another.' : problem(result, 'This set changed. Check it.'));
		}
		if (!wasSaved) return showToast(problem(result, "Couldn't save the set. Try again."));
		await closeSheet();
		await refreshQuietly('coach:workout');
		showToast(done ? `Corrected: ${saved}.` : `Added ${saved}.`);
	}
	async function removeSet(event: SubmitEvent) {
		event.preventDefault();
		if (!opened || busy) return;
		const { id, row, exerciseId } = opened;
		if (row && !row.done) {
			const move = exercises.find((e) => e.exerciseId === exerciseId);
			if (move) move.rows = move.rows.filter((r) => r.id !== id);
			active = null;
			await closeSheet();
			return;
		}
		busy = true;
		const fields = { workoutSessionId: data.session.id, id };
		const removed = rowText(opened, values);
		const result = await postAction(actionUrl('removeSet'), fields);
		const gone = await wentThrough(result, () => !setsOf(exerciseId).some((s) => s.id === id));
		busy = false;
		if (!gone) return showToast(problem(result, "Couldn't remove the set. Try again."));
		await closeSheet();
		await refreshQuietly('coach:workout');
		showToast(`Removed ${removed}.`, {
			label: 'Undo',
			run: async () => {
				const back = await postAction(actionUrl('restoreSet'), fields);
				if (!(await wentThrough(back, () => setsOf(exerciseId).some((s) => s.id === id)))) return showToast(problem(back, "Couldn't bring the set back. Try again."));
				await refreshQuietly('coach:workout');
			}
		});
	}

	// ---- Finish, reopen, remove ----
	async function changeWorkout(event: SubmitEvent, action: 'finish' | 'reopen' | 'remove') {
		event.preventDefault();
		if (busy) return;
		busy = true;
		const fields = { workoutSessionId: data.session.id };
		const result = await postAction(actionUrl(action), fields);
		// A removed workout has no page to read again: removing it once more tells.
		const changed = action === 'remove' ? result.type === 'success' : await wentThrough(result, () => !!data.session.finishedAt === (action === 'finish'));
		busy = false;
		if (!changed) return showToast(problem(result, "Couldn't change the workout. Try again."));
		if (action === 'remove') {
			const { title } = data.session.workout;
			const restorable = setCount > 0;
			await goto('/train', { refreshAll: true });
			return showToast(`Removed ${title}.`, restorable
				? {
						label: 'Undo',
						run: async () => {
							const back = await postAction('/train/workout?/restore', fields);
							if (back.type !== 'success') return showToast(problem(back, "Couldn't bring the workout back. Try again."));
							await goto(`/train/workout?session=${fields.workoutSessionId}`, { refreshAll: true });
						}
					}
				: undefined);
		}
		await closeSheet();
		resting = null;
		await refreshQuietly('all');
		window.scrollTo({ top: 0 });
	}

	// ---- Guide, add and swap sheets ----
	const guideIndex = $derived(sheetAbout('guide'));
	const guide = $derived(guideIndex === undefined ? null : data.exercises[Number(guideIndex)]);
	function openGuide(event: MouseEvent, move: Ex) {
		event.preventDefault();
		void openSheet('guide', String(move.guide));
	}

	// The "…" sheet: guide, sides, superset, swap or remove one exercise.
	const actionsFor = $derived(exercises.find((e) => e.exerciseId === (sheetAbout('exercise-actions') ?? data.selected)) ?? null);
	const actionsDone = $derived(actionsFor?.rows.filter((r) => r.done).length ?? 0);
	const grouped = $derived(
		actionsFor?.superset ? exercises.filter((e) => e.superset === actionsFor.superset) : actionsFor ? [actionsFor] : []
	);
	const openActions = (move: Ex) => void openSheet('exercise-actions', move.exerciseId);
	type Found = NonNullable<NonNullable<typeof data.picking>['found']>;
	const nothing: Found = { items: [], noGear: 0 };
	let pickerTarget = $state<string | null>(null);
	const swapFor = $derived(exercises.find((e) => e.exerciseId === (pickerTarget ?? data.picking?.swap?.exerciseId)) ?? null);
	let draftQuery = $state<string | null>(null);
	const query = $derived(draftQuery ?? data.picking?.query ?? '');
	let foundNow = $state<Found | null>(null);
	const found = $derived(foundNow ?? data.picking?.found ?? nothing);
	/** Only what needs none of the swapped exercise's gear: the rack is taken. */
	let otherGear = $state(untrack(() => data.picking?.otherGear ?? false));
	let searching = $state(false);
	let searchTimer: ReturnType<typeof setTimeout> | undefined;
	let searchRequest: AbortController | undefined;

	function openPicker(swap: Ex | null) {
		pickerTarget = swap?.exerciseId ?? 'add';
		draftQuery = '';
		foundNow = nothing;
		otherGear = false;
		void openSheet('exercise-picker');
		void search();
	}

	async function search() {
		searchRequest?.abort();
		const controller = new AbortController();
		searchRequest = controller;
		searching = true;
		const params = new URLSearchParams({ session: data.session.id });
		if (query.trim()) params.set('q', query.trim());
		if (swapFor) params.set('instead', swapFor.exerciseId);
		if (swapFor && otherGear) params.set('otherGear', '');
		try {
			const response = await fetch(`/train/workout/choices?${params}`, { signal: controller.signal });
			const answer = response.ok ? ((await response.json()) as Found) : nothing;
			if (!controller.signal.aborted) foundNow = answer;
		} catch {
			if (!controller.signal.aborted) foundNow = nothing;
		} finally {
			if (!controller.signal.aborted) searching = false;
		}
	}

	function onQuery(event: Event) {
		draftQuery = (event.currentTarget as HTMLInputElement).value;
		clearTimeout(searchTimer);
		searchTimer = setTimeout(search, 220);
	}

	let editing = $state(false);
	async function changeExercise(event: SubmitEvent) {
		event.preventDefault();
		if (editing) return;
		editing = true;
		try {
			const form = new FormData(event.currentTarget as HTMLFormElement);
			const fields = Object.fromEntries([...new Set(form.keys())].map((key) => [key, form.getAll(key).map(String)]));
			const result = await postAction(actionUrl('edit'), fields);
			if (!(await wentThrough(result, () => data.session.version > Number(fields.version[0])))) {
				if (result.type === 'failure' && result.status === 409) await refreshQuietly('coach:workout');
				showToast(problem(result, "Couldn't change the workout. Try again."));
				return;
			}
			await closeSheet();
			if (fields.op[0] === 'swap' && pickedId === fields.from[0]) pickedId = fields.to[0];
			// Done another way now, so what stood in its sets doesn't fit any more.
			if (fields.op[0] === 'lowering') delete drafts[fields.exerciseId[0]];
			await refreshQuietly('coach:workout');
		} finally {
			editing = false;
		}
	}

	/** Today's target: "3 × 10 · 35 lb · each side". */
	const targetText = (move: Ex) => {
		const equipment = data.exercises[move.guide]?.guide?.equipment ?? [];
		return [setsText(move.plan), loadAim(move.plan, equipment, unit), ...howText(move.plan)].filter(Boolean).join(' · ');
	};
	const canLower = (move: Ex) => data.session.workout.canLower.includes(move.exerciseId);
	/** The weight is one up or down from last time's, and only the owner knows which that is. */
	const needsLoad = (move: Ex, row: Row) => !!move.plan.aim?.step && row.kind === 'work' && !row.done;

	const setCount = $derived(
		exercises.reduce((n, e) => n + e.rows.filter((r) => r.done).length, 0) + data.takenOut.reduce((n, e) => n + e.sets.length, 0)
	);
	const toDo = $derived(exercises.reduce((n, e) => n + workingSets(e.rows.filter((r) => !r.done && !r.added)), 0));
	const editSets = { href: setHref, open: openLogged };
	/** Everything planned, with its sets, for a finished workout. */
	const doneMoves = $derived(moves.map((m) => ({ ...m, sets: setsOf(m.exerciseId) })));
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));
	const thumbOf = (move: Ex) => data.exercises[move.guide]?.guide?.thumbnailUrl ?? null;
	const prevText = (set: SetNumbers | undefined) => {
		if (!set) return '—';
		const load = loadText(set, unit);
		const amount = set.durationSec !== null ? `${set.durationSec} s` : String(set.reps ?? '—');
		return load ? `${amount} × ${load}` : set.durationSec !== null ? amount : `${amount} reps`;
	};
</script>

<svelte:head><title>{data.session.workout.title} · Workout</title></svelte:head>

{#snippet sessionFields()}
	<input type="hidden" name="workoutSessionId" value={data.session.id} />
{/snippet}

{#snippet editFields(op: string)}
	{@render sessionFields()}
	<input type="hidden" name="version" value={data.session.version} />
	<input type="hidden" name="op" value={op} />
{/snippet}

{#snippet thumb(url: string | null, size: number)}
	<Dumbbell size={size} aria-hidden="true" />
	{#if url}<img src={url} alt="" loading="lazy" onerror={(e) => e.currentTarget.remove()} />{/if}
{/snippet}

<svelte:window
	onpointerdowncapture={(event) => (pointer = event.pointerType)}
	onkeydown={(event) => {
		pointer = '';
		if (event.key === 'Escape' && entering) closePad();
	}}
/>

<div class="workout" class:entering style:--pad="{entering ? padHeight : 0}px">
	{#if data.session.summary}
		{@const summary = data.session.summary}
		{@const finished = data.session.finishedAt}
		{@const worked = [...new Set([...data.session.workout.exercises, ...data.takenOut].filter((e) => setsOf(e.exerciseId).length).flatMap((e) => e.primaryAreas))]}
		<header class="pc-navbar done-bar">
			<a class="pc-iconbtn" href="/" aria-label="Close"><X size={22} aria-hidden="true" /></a>
			<span class="pc-navbar__title">Workout complete</span>
		</header>
		<section class="completed" aria-labelledby="done-h">
			{#if finished}
				<p class="pc-caption center">
					{workoutWhen({ ...data.session, finishedAt: finished })}
				</p>
			{/if}
			<h1 class="pc-title center" id="done-h">{data.session.workout.title}</h1>
			{#if worked.length}
				<div class="pc-card map">
					<MuscleMap primary={worked} label="Muscles worked" summary="Worked: {worked.map((a) => areaLabel[a] ?? a).join(', ')}." />
				</div>
			{/if}
			<dl class="pc-card pc-triad stats">
				<div><dt class="pc-stat__label">Sets</dt><dd class="pc-stat__value">{summary.sets}</dd></div>
				{#if summary.reps}<div><dt class="pc-stat__label">Reps</dt><dd class="pc-stat__value">{fmt(summary.reps)}</dd></div>{/if}
				{#if summary.durationSec}<div><dt class="pc-stat__label">Time held</dt><dd class="pc-stat__value">{clock(summary.durationSec)}</dd></div>{/if}
				{#if summary.volumeLb !== null}
					<div><dt class="pc-stat__label">Volume</dt><dd class="pc-stat__value">{fmt(fromLb(summary.volumeLb, unit))}<small>{unit}</small></dd></div>
				{/if}
			</dl>
			{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
			<h2 class="pc-sr">Sets</h2>
			<div class="logged"><LoggedSets moves={doneMoves} {unit} edit={editSets} /></div>
			<div class="done-actions">
				<a class="pc-btn pc-btn--lg pc-btn--primary" href="/">Done</a>
				<form method="POST" action={actionUrl('reopen')} onsubmit={(e) => changeWorkout(e, 'reopen')}>
					{@render sessionFields()}
					<button class="pc-btn pc-btn--lg" disabled={busy}>Reopen workout</button>
				</form>
				<a class="pc-btn pc-btn--lg pc-btn--plain" href="/train/history">History</a>
				<form method="POST" action={actionUrl('remove')} onsubmit={(e) => changeWorkout(e, 'remove')}>
					{@render sessionFields()}
					<button class="pc-btn pc-btn--lg pc-btn--plain danger" disabled={busy}>Remove workout</button>
				</form>
			</div>
		</section>
	{:else}
		<header class="pc-sesbar">
			<a class="pc-iconbtn" href="/train" aria-label="Minimize workout"><X size={22} aria-hidden="true" /></a>
			<CueToggle />
			<div class="ses-title">
				{#if data.session.loggedAt}
					<span class="pc-sesbar__clock">{dayLabel(data.session.startedAt)}</span>
				{:else}
					<span class="pc-sesbar__clock" aria-label="Elapsed {clock(elapsed)}">{clock(elapsed)}</span>
				{/if}
				<h1 class="pc-row__meta">{data.session.workout.title} · {focus + 1} of {exercises.length}</h1>
			</div>
			{#if mounted && !data.session.loggedAt}
				{#if resting}
					<button type="button" class="pc-restpill is-on" onclick={() => (resting = null)} aria-label="Rest {restLabel(restLeft)} left. Skip rest">
						<Timer size={16} aria-hidden="true" /><span class="pc-num">{restLabel(restLeft)}</span>
					</button>
				{:else if ex}
					<button type="button" class="pc-restpill" onclick={() => startRest(ex.restSec)} aria-label="Start a {restLabel(ex.restSec)} rest">
						<Timer size={16} aria-hidden="true" />Rest
					</button>
				{/if}
			{/if}
		</header>

		<nav class="pc-thumbs strip" aria-label="Moves">
			{#each exercises as move, i (move.exerciseId)}
				{@const allDone = move.rows.every((r) => r.done)}
				<a
					href="{workoutUrl}&ex={encodeURIComponent(move.exerciseId)}"
					class:is-done={allDone}
					class:is-joined={!!move.superset && exercises[i - 1]?.superset === move.superset}
					aria-current={i === focus ? 'step' : undefined}
					aria-label="{move.name}{move.superset ? ', superset' : ''}{allDone ? ', done' : ''}"
					data-sveltekit-replacestate
					data-sveltekit-noscroll
					onclick={(e) => pick(e, i)}
				>
					{@render thumb(thumbOf(move), 18)}
				</a>
			{/each}
		</nav>
		{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}

		{#if ex}
			{@const g = data.exercises[ex.guide]?.guide}
			{@const clip = g?.media.find((m) => m.kind === 'video3d')}
			{@const photos = g?.media.filter((m) => m.kind === 'image') ?? []}
			<section class="move" aria-labelledby="move-h">
				<div class="move-head">
					<div>
						<h2 class="pc-title" id="move-h">{ex.name}</h2>
						<p class="pc-callout">
							{nextRow < 0
								? 'All sets logged'
								: ex.rows[nextRow].kind === 'warmup'
									? 'Warm-up'
									: `Set ${parseInt(labels[nextRow], 10)} of ${workingSets(ex.rows)}${ex.rows[nextRow].side ? `, ${ex.rows[nextRow].side} side` : ''}`} · target {targetText(ex)}
						</p>
						{#if ex.plan.basis}<p class="basis">{ex.plan.basis}</p>{/if}
						{#if partners.length}<p class="pc-footnote">Superset with {partners.map((p) => p.name).join(' and ')}</p>{/if}
						{#if gap}<p class="pc-footnote">{gap}</p>{/if}
						{#if data.exercises[ex.guide]?.planned.lighterLoadNote}
							<p class="pc-footnote">{data.exercises[ex.guide].planned.lighterLoadNote}</p>
						{/if}
					</div>
					<a
						class="pc-iconbtn is-filled"
						href="{workoutUrl}&exercise={ex.exerciseId}#exercise-actions"
						onclick={(event) => {
							event.preventDefault();
							openActions(ex);
						}}
						aria-label="{ex.name} actions"
					>
						<Ellipsis size={20} aria-hidden="true" />
					</a>
				</div>

				<div class="guide">
				{#if clip && clip.kind === 'video3d'}
					{#key ex.exerciseId}<ClipGuide name={ex.name} url={clip.url} posterUrl={clip.posterUrl} cues={clip.cues} />{/key}
				{:else if photos.length}
					<div class="photos">{#key ex.exerciseId}<PhotoPair {photos} name={ex.name} />{/key}</div>
				{:else}
					<a class="pc-btn pc-btn--sm guide-link" href="/train/exercises/{ex.exerciseId}" onclick={(e) => openGuide(e, ex)}
						><BookOpen size={16} aria-hidden="true" />How to do it</a
					>
				{/if}
				{#if entering && (clip || photos.length)}
					<button type="button" class="enlarge" onclick={closePad} aria-label="Hide keypad and show the demonstration"></button>
				{/if}
				</div>

				<div class="sets">
				<div class="pc-card table" bind:this={table}>
					<div class="pc-settable" role="table" aria-label="Sets for {ex.name}">
						<div class="row" role="row">
							<span class="pc-settable__h" role="columnheader">Set</span>
							<span class="pc-settable__h" role="columnheader">Last time</span>
							<span class="pc-settable__h" role="columnheader">Load</span>
							<span class="pc-settable__h" role="columnheader">{ex.timed ? 'Secs' : 'Reps'}</span>
							<span class="pc-settable__h" role="columnheader">RPE</span>
							<span class="pc-settable__h" role="columnheader"><Check size={14} aria-label="Logged" /></span>
						</div>
						{#each ex.rows as row, i (row.id)}
							{@const formId = `set-${row.id}`}
							{@const name = rowName(row, labels[i])}
							{@const isTarget = entering && target?.row === i}
							<div class="row" role="row" data-set>
								<span role="cell"
									><a
										class="pc-circle"
										class:is-done={row.done}
										class:is-cur={!row.done && i === nextRow}
										class:warmup={row.kind === 'warmup'}
										href={setHref(ex.exerciseId, row.done ? row.id : 'new')}
										aria-label="{name}: {row.done ? 'correct or remove' : 'side, warm-up and more'}"
										onclick={(event) => openRow(event, ex, row, labels[i])}>{labels[i]}</a
									></span
								>
								<span role="cell" class="pc-setprev">{prevText(before[i])}</span>
								<span role="cell">
									{#if ex.unloaded && !row.mode}
										<a
											class="pc-cell is-muted"
											href={setHref(ex.exerciseId, row.done ? row.id : 'new')}
											aria-label="Bodyweight, {name}: change the load"
											onclick={(event) => openRow(event, ex, row, labels[i])}>BW</a
										>
									{:else}
										{#if row.mode}<span class="sign" aria-hidden="true">{row.mode === 'added' ? '+' : '−'}</span>{/if}
										<input
											class="pc-cell"
											class:signed={row.mode}
											class:is-active={isTarget && target?.field === 'load'}
											form={formId}
											name="load"
											inputmode={mounted ? 'none' : 'decimal'}
											placeholder={needsLoad(ex, row) ? (ex.plan.aim?.step === 'up' ? '↑' : '↓') : '—'}
											required={needsLoad(ex, row)}
											autocomplete="off"
											aria-label="{row.mode === 'added' ? 'Added load' : row.mode === 'assisted' ? 'Help' : 'Load'} in {loadUnitName(unit)}, {name}"
											bind:value={row.load}
											readonly={row.done}
											onfocus={(e) => enter(e.currentTarget, i, 'load')}
											onclick={(e) => (row.done ? openRow(e, ex, row, labels[i]) : !entering && enter(e.currentTarget, i, 'load'))}
										/>
									{/if}
								</span>
								<span role="cell">
									<input
										class="pc-cell"
										class:is-active={isTarget && target?.field === 'reps'}
										form={formId}
										name={ex.timed ? 'durationSec' : 'reps'}
										inputmode={mounted ? 'none' : 'numeric'}
										required
										autocomplete="off"
										aria-label="{ex.timed ? 'Seconds' : 'Reps'}, {name}"
										bind:value={row.reps}
										readonly={row.done}
										onfocus={(e) => enter(e.currentTarget, i, 'reps')}
										onclick={(e) => (row.done ? openRow(e, ex, row, labels[i]) : !entering && enter(e.currentTarget, i, 'reps'))}
									/>
								</span>
								<span role="cell">
									<input
										class="pc-cell"
										class:is-active={isTarget && target?.field === 'rpe'}
										form={formId}
										name="rpe"
										inputmode={mounted ? 'none' : 'decimal'}
										placeholder="—"
										autocomplete="off"
										aria-label="RPE, {name}{row.done ? (row.rpe ? '' : ', not recorded') : ', optional'}"
										bind:value={row.rpe}
										readonly={row.done}
										onfocus={(e) => enter(e.currentTarget, i, 'rpe')}
										onclick={(e) => (row.done ? openRow(e, ex, row, labels[i]) : !entering && enter(e.currentTarget, i, 'rpe'))}
									/>
								</span>
								<span role="cell">
									{#if row.done}
										<span class="pc-tick is-on" role="img" aria-label="{name} logged"><Check size={16} strokeWidth={3} aria-hidden="true" /></span>
									{:else}
										<form id={formId} method="POST" action={actionUrl('log')} onsubmit={(e) => log(e, ex, row)}>
											<input type="hidden" name="requestId" value={row.id} />
											<input type="hidden" name="loggedBefore" value={ex.rows.filter((r) => r.done).length} />
											<input type="hidden" name="kind" value={row.kind} />
											<input type="hidden" name="side" value={row.side ?? ''} />
											<input type="hidden" name="loadMode" value={row.mode ?? (ex.unloaded ? '' : 'plain')} />
											<input type="hidden" name="exerciseId" value={ex.exerciseId} />
											{@render sessionFields()}
											<input type="hidden" name="loadUnit" value={unit} />
											<button class="pc-tick" disabled={row.saving} aria-label="Log {name.toLowerCase()}">
												<Check size={16} strokeWidth={3} aria-hidden="true" />
											</button>
										</form>
									{/if}
								</span>
							</div>
						{/each}
					</div>
					<div class="pc-actions table-actions">
						<a
							class="pc-btn pc-btn--sm"
							href="{workoutUrl}&ex={encodeURIComponent(ex.exerciseId)}&extra={ex.exerciseId}"
							onclick={(event) => {
								event.preventDefault();
								addSet(ex);
							}}><Plus size={16} aria-hidden="true" />Add set</a
						>
						{#if canLower(ex) && ex.plan.version !== 'lowering' && nextRow >= 0}
							<form method="POST" action={actionUrl('edit')} onsubmit={changeExercise}>
								{@render editFields('lowering')}
								<input type="hidden" name="exerciseId" value={ex.exerciseId} />
								<input type="hidden" name="on" value="true" />
								<button class="pc-btn pc-btn--sm" disabled={editing}>Only lower</button>
							</form>
						{/if}
						{#if mounted}
							<button type="button" class="pc-btn pc-btn--sm" onclick={() => addWarmup(ex)}><Plus size={16} aria-hidden="true" />Warm-up</button>
						{/if}
					</div>
				</div>

				<div class="pc-actions flow">
					{#if nextRow < 0 && nextMove >= 0}
						<a
							class="pc-btn pc-btn--primary"
							id="next-move"
							href="{workoutUrl}&ex={encodeURIComponent(exercises[nextMove].exerciseId)}"
							onclick={(e) => pick(e, nextMove)}>Next: {exercises[nextMove].name}</a
						>
					{/if}
					<a
						class="pc-btn"
						href="{workoutUrl}&picker=add#exercise-picker"
						onclick={(event) => {
							event.preventDefault();
							openPicker(null);
						}}><Plus size={16} aria-hidden="true" />Add exercise</a
					>
					<a class="pc-btn" id="finish" class:pc-btn--primary={current < 0} href="#finish-workout">Finish</a>
				</div>
				<StopNote />
				{#if data.takenOut.length}
					<div class="pc-sh"><h2 class="pc-sh__title">Also done</h2></div>
					<LoggedSets moves={data.takenOut} {unit} edit={editSets} />
				{/if}
				</div>
			</section>
		{:else}
			<div class="pc-empty">
				<p class="pc-empty__title">No moves left</p>
				<p class="pc-empty__body">Add an exercise or finish the workout.</p>
				<div class="pc-actions">
					<a class="pc-btn" href="{workoutUrl}&picker=add#exercise-picker">Add exercise</a>
					<a class="pc-btn pc-btn--primary" href="#finish-workout">Finish</a>
				</div>
			</div>
		{/if}

		{#if ex && target && entering}
			<Keypad
				bind:height={padHeight}
				hint="{fieldName(target.field)} for {rowName(ex.rows[target.row], labels[target.row]).toLowerCase()}{hint}"
				{step}
				decimal={target.field !== 'reps'}
				logLabel="Log {rowName(ex.rows[target.row], labels[target.row]).toLowerCase()}"
				saving={ex.rows[target.row].saving}
				onpress={press}
				onlog={go}
				onclose={closePad}
			>
				{#snippet rest()}
					{#if resting}
						<button type="button" class="pc-restpill is-on" onclick={() => (resting = null)}>Rest <span class="pc-num">{restLabel(restLeft)}</span> · Skip</button>
					{/if}
				{/snippet}
			</Keypad>
		{/if}
	{/if}
</div>

<Sheet id="guide" title={guide?.planned.name ?? 'Exercise'}>
	{#if guide?.guide}
		{@const g = guide.guide}
		{@const clip = g.media.find((m) => m.kind === 'video3d')}
		{@const photos = g.media.filter((m) => m.kind === 'image')}
		{#if clip && clip.kind === 'video3d'}
			{#key guideIndex}<ClipGuide name={guide.planned.name} url={clip.url} posterUrl={clip.posterUrl} cues={clip.cues} />{/key}
		{:else if photos.length}
			{#key guideIndex}<PhotoPair {photos} name={guide.planned.name} />{/key}
		{/if}
		<!-- Clip keyframes are the guide when the catalog has them. -->
		{#if !(clip?.kind === 'video3d' && validCues(clip.cues).length)}
			<Instructions steps={g.instructions} id="guide-how" />
		{/if}
		<div class="pc-card guide-map">
			<MuscleMap
				primary={g.primaryAreas}
				secondary={g.secondaryAreas}
				label="{guide.planned.name} muscle map"
				captions
				summary="Primary: {g.primaryAreas.map((a) => areaLabel[a] ?? a).join(', ')}.{g.secondaryAreas.length
					? ` Secondary: ${g.secondaryAreas.map((a) => areaLabel[a] ?? a).join(', ')}.`
					: ''}"
			/>
		</div>
		<p class="pc-section-note">{g.source.attribution || g.source.name} · {g.source.license}</p>
	{/if}
</Sheet>

<Sheet id="exercise-actions" title={actionsFor?.name ?? 'Exercise'}>
	{#if actionsFor}
		<ul class="pc-card is-flush pc-list actions">
			<li>
				<a class="pc-row" href="/train/exercises/{actionsFor.exerciseId}" onclick={(event) => openGuide(event, actionsFor)}>
					<span class="pc-row__lead"><BookOpen size={20} aria-hidden="true" /></span>
					<span class="pc-row__title">Exercise guide</span>
				</a>
			</li>
			{#if mounted}
				<li>
					<button type="button" class="pc-row" onclick={() => toggleSides(actionsFor)}>
						<span class="pc-row__lead"><SplitSquareHorizontal size={20} aria-hidden="true" /></span>
						<span class="pc-row__title">{splits(actionsFor) ? 'Log each side' : 'Log both sides together'}</span>
					</button>
				</li>
			{/if}
			{#if canLower(actionsFor)}
				{@const lowering = actionsFor.plan.version === 'lowering'}
				<li>
					<form method="POST" action={actionUrl('edit')} onsubmit={changeExercise}>
						{@render editFields('lowering')}
						<input type="hidden" name="exerciseId" value={actionsFor.exerciseId} />
						<input type="hidden" name="on" value={String(!lowering)} />
						<button class="pc-row" disabled={editing}>
							<span class="pc-row__lead"><ArrowDownToLine size={20} aria-hidden="true" /></span>
							<span class="pc-row__body">
								<span class="pc-row__title">{lowering ? 'Whole ones again' : 'Only lower'}</span>
								{#if !lowering}<span class="pc-row__sub">For when you can't do a whole one yet</span>{/if}
							</span>
						</button>
					</form>
				</li>
			{/if}
			{#if exercises.length > 1}
				<li>
					{#if actionsFor.superset}
						<form method="POST" action={actionUrl('edit')} onsubmit={changeExercise}>
							{@render editFields('separate')}
							<input type="hidden" name="exerciseId" value={actionsFor.exerciseId} />
							<button class="pc-row" disabled={editing}>
								<span class="pc-row__lead"><Link2Off size={20} aria-hidden="true" /></span>
								<span class="pc-row__title">Take out of the superset</span>
							</button>
						</form>
					{/if}
					{#if grouped.length < Math.min(4, exercises.length)}
						<details>
							<summary class="pc-row">
								<span class="pc-row__lead"><Link size={20} aria-hidden="true" /></span>
								<span class="pc-row__title">{actionsFor.superset ? 'Add to the superset' : 'Superset with…'}</span>
								<ChevronDown class="pc-row__chev" size={18} aria-hidden="true" />
							</summary>
							{#each exercises.filter((e) => !grouped.includes(e)) as other (other.exerciseId)}
								<form method="POST" action={actionUrl('edit')} onsubmit={changeExercise}>
									{@render editFields('superset')}
									{#each [...grouped, other] as e (e.exerciseId)}<input type="hidden" name="exerciseIds" value={e.exerciseId} />{/each}
									<button class="pc-row partner" disabled={editing}><span class="pc-row__title">{other.name}</span></button>
								</form>
							{/each}
						</details>
					{/if}
				</li>
			{/if}
			{#if !actionsDone || actionsFor.rows.some((r) => !r.done)}
			<li>
				<a
					class="pc-row"
					href="{workoutUrl}&picker={actionsFor.exerciseId}#exercise-picker"
					onclick={(event) => {
						event.preventDefault();
						openPicker(actionsFor);
					}}
				>
					<span class="pc-row__lead"><ArrowLeftRight size={20} aria-hidden="true" /></span>
					<span class="pc-row__title">{actionsDone ? 'Swap for the sets left' : 'Swap exercise'}</span>
				</a>
			</li>
			<li>
				<form method="POST" action={actionUrl('edit')} onsubmit={changeExercise}>
					{@render editFields('remove')}
					<input type="hidden" name="exerciseId" value={actionsFor.exerciseId} />
					<button class="pc-row danger" disabled={editing}>
						<span class="pc-row__lead"><Trash2 size={20} aria-hidden="true" /></span>
						<span class="pc-row__title">{actionsDone ? 'Skip the sets left' : 'Remove exercise'}</span>
					</button>
				</form>
			</li>
			{/if}
		</ul>
		{#if actionsDone}<p class="pc-section-note">The {actionsDone === 1 ? 'set' : `${actionsDone} sets`} you logged {actionsDone === 1 ? 'stays' : 'stay'} in this workout.</p>{/if}
	{/if}
</Sheet>

<Sheet id="set" title={setTitle}>
	{#if opened}
		<!-- A set to do is its own row: what is typed is in it already, and stays. -->
		<form class="set-form" data-autosave={opened.row && !opened.done ? '' : undefined} method="POST" action={actionUrl(opened.done ? 'correct' : 'log')} onsubmit={saveSet}>
			{@render sessionFields()}
			<input type="hidden" name="exerciseId" value={opened.exerciseId} />
			{#if opened.done}
				<input type="hidden" name="id" value={opened.id} />
				<input type="hidden" name="version" value={opened.version} />
			{:else}
				<input type="hidden" name="requestId" value={opened.id} />
			{/if}
			<SetFields bind:values timed={opened.timed} unloaded={opened.unloaded} {unit} />
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={busy}>{opened.done ? 'Save' : 'Log set'}</button>
		</form>
		{#if opened.done || opened.row?.added}
			<form method="POST" action={actionUrl('removeSet')} onsubmit={removeSet}>
				{@render sessionFields()}
				<input type="hidden" name="exerciseId" value={opened.exerciseId} />
				<input type="hidden" name="id" value={opened.id} />
				<button class="pc-btn pc-btn--lg pc-btn--plain danger wide" disabled={busy}>Remove set</button>
			</form>
		{/if}
	{/if}
</Sheet>

<Sheet id="exercise-picker" title={swapFor ? `Swap ${swapFor.name}` : 'Add exercise'} reopens={false}>
	<form
		method="GET"
		action="/train/workout#exercise-picker"
		onsubmit={(event) => {
			event.preventDefault();
			clearTimeout(searchTimer);
			void search();
		}}
	>
		<input type="hidden" name="session" value={data.session.id} />
		<input type="hidden" name="picker" value={swapFor?.exerciseId ?? 'add'} />
		<label class="pc-search">
			<Search size={18} aria-hidden="true" />
			<span class="pc-sr">Search exercises</span>
			<input type="search" name="q" placeholder="Search" value={query} oninput={onQuery} />
		</label>
		{#if swapFor}
			<label class="pc-chip gear">
				<input
					type="checkbox"
					name="otherGear"
					checked={otherGear}
					onchange={(event) => {
						otherGear = event.currentTarget.checked;
						void search();
					}}
				/>Other equipment
			</label>
		{/if}
	</form>
	<ul class="pc-card is-flush pc-list results" aria-busy={searching}>
		{#each found.items as choice (choice.id)}
			<li>
				<form method="POST" action="{actionUrl('edit')}&picker={swapFor?.exerciseId ?? 'add'}&q={encodeURIComponent(query)}" onsubmit={changeExercise}>
					{@render editFields(swapFor ? 'swap' : 'add')}
					{#if swapFor}<input type="hidden" name="from" value={swapFor.exerciseId} />{/if}
					<input type="hidden" name={swapFor ? 'to' : 'exerciseId'} value={choice.id} />
					<button class="pc-row" disabled={editing}>
						<span class="pc-thumb is-sm">{@render thumb(choice.thumbnailUrl, 16)}</span>
						<span class="pc-row__body">
							<span class="pc-row__title">{choice.name}</span>
							<span class="pc-row__sub">{choice.primaryAreas.map((a) => areaLabel[a] ?? a).join(', ')}</span>
						</span>
					</button>
				</form>
			</li>
		{:else}
			<li class="pc-row pc-callout">{searching ? 'Searching…' : 'No exercises found.'}</li>
		{/each}
	</ul>
	{#if found.noGear && query.trim()}
		<p class="pc-section-note">{found.noGear} more {found.noGear === 1 ? 'needs' : 'need'} equipment {data.session.workout.locationName} doesn't have.</p>
	{/if}
</Sheet>

<Sheet id="finish-workout" title={setCount ? 'Finish workout' : 'End workout'}>
	{#if setCount}
		<p class="pc-callout">
			{setCount}
			{setCount === 1 ? 'set' : 'sets'} logged{toDo ? `, ${toDo} not done` : ''}.
		</p>
		<form method="POST" action={actionUrl('finish')} onsubmit={(e) => changeWorkout(e, 'finish')}>
			{@render sessionFields()}
			<button class="pc-btn pc-btn--lg pc-btn--primary wide" disabled={busy}>Finish workout</button>
		</form>
	{:else}
		<p class="pc-callout">No sets logged yet, so there is nothing to keep.</p>
	{/if}
	<form method="POST" action={actionUrl('remove')} onsubmit={(e) => changeWorkout(e, 'remove')}>
		{@render sessionFields()}
		<button class="pc-btn pc-btn--lg wide {setCount ? 'pc-btn--plain danger' : 'pc-btn--accent'}" disabled={busy}
			>{setCount ? `Remove workout and its ${setCount === 1 ? 'set' : 'sets'}` : 'Discard workout'}</button
		>
	</form>
</Sheet>

<style>
	.workout {
		max-width: 44rem;
		min-height: 100dvh;
		margin-inline: auto;
		padding: 0 var(--space-4) calc(var(--space-6) + var(--pad, 0px));
	}
	.pc-sesbar {
		margin-inline: calc(var(--space-4) * -1);
		background: var(--bg);
	}
	.ses-title {
		min-width: 0;
	}
	.ses-title h1 {
		margin: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.strip {
		margin: var(--space-2) calc(var(--space-4) * -1) 0;
		padding: 2px var(--space-4);
	}
	.strip a,
	.pc-thumb {
		position: relative;
	}
	:is(.strip a, .pc-thumb) :global(svg) {
		position: absolute;
	}
	:is(.strip a, .pc-thumb) img {
		position: relative;
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.move {
		margin-top: var(--space-4);
	}
	.move-head {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-1);
	}
	.move-head .pc-callout {
		margin-top: 2px;
	}
	.basis {
		max-width: 60ch;
		margin: var(--space-1) 0 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.guide {
		position: relative;
		min-width: 0;
	}
	.photos {
		margin-block: var(--space-3);
	}
	.enlarge {
		position: absolute;
		inset: 0;
		border-radius: var(--radius-md);
	}
	.guide-link {
		margin-block: var(--space-3);
	}
	.table {
		margin-top: var(--space-4);
		padding: var(--space-3);
	}
	.pc-settable {
		grid-template-columns: 28px minmax(44px, 1fr) minmax(44px, 58px) repeat(2, minmax(40px, 46px)) 28px;
		row-gap: var(--space-2);
	}
	.row {
		display: grid;
		grid-column: 1 / -1;
		grid-template-columns: subgrid;
		align-items: center;
	}
	.pc-settable [role='cell']:first-child {
		display: grid;
		place-items: center;
	}
	.pc-tick:disabled {
		opacity: 0.5;
	}
	.row [role='cell'] {
		position: relative;
		min-width: 0;
	}
	/* The set's number opens it; the tap area is a finger's. */
	a.pc-circle {
		position: relative;
		font-size: 12px;
		text-decoration: none;
	}
	a.pc-circle::after {
		content: '';
		position: absolute;
		inset: -8px;
	}
	.pc-circle.warmup:not(.is-done, .is-cur) {
		background: none;
		box-shadow: inset 0 0 0 1.5px var(--line);
	}
	a.pc-cell {
		text-decoration: none;
	}
	.pc-cell[readonly] {
		cursor: pointer;
	}
	.sign {
		position: absolute;
		inset: 0 auto 0 7px;
		display: grid;
		place-items: center;
		color: var(--ink-2);
		font-weight: 700;
		pointer-events: none;
	}
	.pc-cell.signed {
		padding-left: 14px;
	}
	/* Moves of a superset stand together. */
	.strip a.is-joined {
		margin-left: -4px;
	}
	/* Phones with the keypad up: the clip sits beside the name, so the sets fit above the pad. */
	@media not (min-width: 48rem) {
		.entering .move {
			display: grid;
			grid-template-columns: 96px minmax(0, 1fr);
			gap: 0 var(--space-3);
			margin-top: var(--space-3);
		}
		.entering .move-head {
			grid-area: 1 / 2;
			align-self: center;
			margin: 0;
		}
		.entering .move-head :is(.pc-title, .pc-callout) {
			display: -webkit-box;
			overflow: hidden;
			-webkit-line-clamp: 2;
			line-clamp: 2;
			-webkit-box-orient: vertical;
		}
		.entering .move-head .pc-title {
			font-size: 18px;
			line-height: 22px;
		}
		.entering .move-head :is(.pc-footnote, .basis),
		.entering .guide :global(:is(.chips, .cuenow, .pc-media__time, .failed, .slide, figcaption)) {
			display: none;
		}
		.entering .guide {
			grid-area: 1 / 1;
		}
		.entering .photos {
			margin: 0;
		}
		.entering .guide :global(.pc-media) {
			margin: 0;
			border-radius: var(--radius-md);
		}
		.entering .move:has(.guide-link) {
			grid-template-columns: minmax(0, 1fr);
		}
		.entering .move:has(.guide-link) .move-head {
			grid-column: 1;
		}
		.entering .guide:has(.guide-link) {
			display: none;
		}
		.entering .sets {
			grid-column: 1 / -1;
		}
		.entering .table {
			margin-top: var(--space-3);
		}
	}
	/* Wide: the demonstration and its cues beside the sets. */
	@media (min-width: 48rem) {
		.workout {
			max-width: calc(var(--page-w) + 2 * var(--space-8));
			margin-inline: 0;
			padding-inline: var(--space-8);
		}
		.pc-sesbar,
		.strip {
			margin-inline: calc(var(--space-8) * -1);
			padding-inline: calc(var(--space-8) - 11px) var(--space-8);
		}
		.strip {
			padding-inline-start: var(--space-8);
		}
		.move {
			display: grid;
			grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
			gap: 0 var(--space-6);
			align-items: start;
		}
		.move-head {
			grid-column: 1 / -1;
			margin-bottom: var(--space-3);
		}
		.table {
			margin-top: 0;
		}
		.guide .photos,
		.guide .guide-link {
			margin-top: 0;
		}
		.pc-settable {
			grid-template-columns: 28px minmax(56px, 1fr) minmax(44px, 72px) repeat(2, minmax(40px, 64px)) 28px;
		}
	}
	/* A phone on its side: the pad has the right half. */
	@media (min-width: 36rem) and (max-height: 32rem) {
		.workout.entering {
			padding-right: calc(50% + var(--space-3));
			padding-bottom: var(--space-6);
		}
		.entering .move {
			display: block;
		}
		.entering .guide {
			display: none;
		}
	}
	@media (pointer: coarse) {
		.pc-cell {
			height: 44px;
		}
	}
	.table-actions {
		margin-top: var(--space-3);
	}
	.flow {
		margin-top: var(--space-4);
	}
	.pc-error {
		margin-top: var(--space-3);
	}

	/* Done */
	.completed {
		max-width: 34rem;
		margin-inline: auto;
	}
	.done-bar {
		margin-inline: calc(var(--space-4) * -1);
	}
	.center {
		text-align: center;
	}
	.completed .pc-title {
		margin-top: 4px;
	}
	.map {
		margin-top: var(--space-4);
		padding: var(--space-5) var(--space-8);
	}
	.stats {
		margin-top: var(--space-3);
		padding: 0;
	}
	.stats dd {
		margin: 0;
	}
	.logged {
		margin-top: var(--space-3);
	}
	.done-actions form {
		display: grid;
	}
	.done-actions {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-6);
	}

	/* Sheets */
	.danger {
		color: var(--danger);
	}
	.wide {
		width: 100%;
	}
	.set-form {
		display: grid;
		gap: var(--space-3);
	}
	.actions summary {
		list-style: none;
		cursor: pointer;
	}
	.actions summary::-webkit-details-marker {
		display: none;
	}
	.actions summary :global(.pc-row__chev) {
		margin-left: auto;
	}
	.actions details[open] > summary :global(.pc-row__chev) {
		rotate: 180deg;
	}
	.actions .partner {
		padding-left: 56px;
	}
	.actions .pc-row:disabled,
	.results .pc-row:disabled {
		opacity: 0.45;
		cursor: default;
	}
	.guide-map {
		margin-block: var(--space-3);
		padding-inline: var(--space-10);
	}
	.gear {
		margin-top: var(--space-3);
	}
	.results {
		max-height: 50dvh;
		margin-top: var(--space-3);
		overflow-y: auto;
	}
</style>
