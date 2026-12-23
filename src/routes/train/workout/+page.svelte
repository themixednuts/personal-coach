<script lang="ts">
	import { invalidate } from '$app/navigation';
	import { page } from '$app/state';
	import { tick, untrack } from 'svelte';
	import {
		ArrowLeftRight,
		BookOpen,
		Check,
		Dumbbell,
		Ellipsis,
		Plus,
		Search,
		Timer,
		Trash2,
		X
	} from '@lucide/svelte';
	import { clockTime } from '#lib/dates.js';
	import { validCues } from '#lib/fitness/cues.js';
	import ClipGuide from '#lib/fitness/ClipGuide.svelte';
	import Instructions from '#lib/fitness/Instructions.svelte';
	import Keypad from '#lib/fitness/Keypad.svelte';
	import { areaLabel, dose, restLabel } from '#lib/fitness/labels.js';
	import MuscleMap from '#lib/fitness/MuscleMap.svelte';
	import { fromLb, loadUnitName } from '#lib/fitness/units.js';
	import CueToggle from '#lib/cues/CueToggle.svelte';
	import { say } from '#lib/cues/speaker.svelte.js';
	import { cueText } from '#lib/cues/templates.js';
	import { postAction } from '#lib/ui/action.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * A workout (StSession, StRest, StDone): one move at a time with its clip and cues, the set
	 * table and, for touch, a number keypad; a mouse and keyboard type into the cells. Without
	 * JavaScript the move strip is links (`?ex=`), the cells are
	 * plain inputs and each tick posts its set.
	 */
	let { data, form }: PageProps = $props();

	/** `rpe` is the owner's own rating: always blank until they give one. */
	type Row = { key: string; requestId: string; reps: string; load: string; rpe: string; done: boolean; saving: boolean };
	type Ex = {
		exerciseId: string;
		name: string;
		areas: readonly string[];
		restSec: number;
		target: string;
		previous: { reps: number | null; durationSec: number | null; loadLb: number | null }[];
		timed: boolean;
		/** Bodyweight moves: the load cell reads BW and sends nothing. */
		unloaded: boolean;
		/** Index into data.exercises when the guide was loaded with the page. */
		guide: number | null;
		rows: Row[];
	};

	// Loads show and are typed in the plan's unit; the server action converts back to pounds.
	const unit = $derived(data.plan.units);
	const fmtLoad = (n: number | null) => (n === null ? '' : String(fromLb(n, unit)));
	// The workout's own data. Deriveds keep their reference when only the layout reloads (the
	// minute refresh), so the rows below are rebuilt only when this page's data really changes.
	const source = $derived(data.exercises);
	const extraId = $derived(data.extra);
	const workoutUrl = $derived(`/train/workout?session=${data.session.id}`);
	const actionUrl = (action: string) => `?/${action}&session=${data.session.id}`;
	const metric = (set: { reps: number | null; durationSec: number | null } | undefined, timed: boolean) =>
		timed ? set?.durationSec : set?.reps;

	// The same initial state on the server and in the browser: logged sets first, then the rest
	// of the prescription prefilled from last time (or the low end of the rep range).
	function initial(): Ex[] {
		return source.map((e, index) => {
			const { prescription } = e.planned;
			const timed = prescription.kind === 'seconds';
			const lastLoad = e.logged.at(-1)?.loadLb ?? e.previous.at(-1)?.loadLb ?? null;
			const done = e.logged.map((s, i) => ({
				key: `${e.planned.exerciseId}-d${i}`,
				requestId: '',
				reps: String(metric(s, timed) ?? ''),
				load: fmtLoad(s.loadLb),
				rpe: String(s.rpe ?? ''),
				done: true,
				saving: false
			}));
			const pendingCount = Math.max(e.planned.sets - done.length, 0);
			const extra = e.planned.exerciseId === extraId;
			const pending = Array.from({ length: pendingCount + Number(extra) }, (_, j) => {
				const i = done.length + j;
				return {
					key: `${e.planned.exerciseId}-${j < pendingCount ? 'p' : 'a'}${i}`,
					requestId: e.requestIds[i] ?? '',
					reps: String(metric(e.previous[i], timed) ?? prescription.low),
					load: fmtLoad(e.previous[i]?.loadLb ?? lastLoad),
					rpe: '',
					done: false,
					saving: false
				};
			});
			return {
				exerciseId: e.planned.exerciseId,
				name: e.planned.name,
				areas: e.planned.primaryAreas,
				restSec: e.planned.restSec,
				target: dose(prescription),
				previous: e.previous,
				timed,
				unloaded: e.planned.prescriptionRule === 'unloaded' || e.planned.prescriptionRule === 'isometric',
				guide: index,
				rows: [...done, ...pending]
			};
		});
	}

	let exercises = $state<Ex[]>(initial());
	const startedAt = $derived(Date.parse(data.session.startedAt));
	let now = $state<number | null>(null);
	let resting = $state<{ endsAt: number; total: number } | null>(null);
	let mounted = $state(false);
	$effect.pre(() => {
		exercises = initial();
	});
	$effect(() => {
		mounted = true;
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
		const slots = { exercise: ex.name, n: nextRow + 1, total: ex.rows.length, dose: ex.target };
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
		return ex.previous[target.row] ? ' · prefilled from last time' : '';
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
		const formEl = document.getElementById(`set-${ex.rows[target.row].key}`) as HTMLFormElement | null;
		formEl?.requestSubmit();
	}
	/** After a typed set: on to the next set's first field, or to what comes after the last one. */
	async function focusNext() {
		await tick();
		const cell = table?.querySelector<HTMLInputElement>('input:not([readonly], [type="hidden"])');
		(cell ?? document.getElementById('next-move') ?? document.getElementById('finish'))?.focus();
	}

	// ---- Logging ----
	async function log(event: SubmitEvent, move: Ex, row: Row) {
		event.preventDefault();
		if (row.saving || row.done) return;
		row.saving = true;
		const result = await postAction(actionUrl('log'), {
			requestId: row.requestId || crypto.randomUUID(),
			exerciseId: move.exerciseId,
			[move.timed ? 'durationSec' : 'reps']: row.reps,
			load: move.unloaded ? '' : row.load,
			loadUnit: unit,
			rpe: row.rpe,
			workoutSessionId: data.session.id
		});
		row.saving = false;
		if (result.type !== 'success') {
			const message = result.type === 'failure' ? result.data?.message : null;
			showToast(typeof message === 'string' ? message : "Couldn't log set. Try again.");
			return;
		}
		const typed = !padOpen && !!table?.contains(document.activeElement);
		row.done = true;
		active = null;
		fresh = true;
		if (typed) void focusNext();
		else if (!move.rows.some((r) => !r.done)) closePad();
		startRest(move.restSec);
		// The move's last set: say what's next. With no rest, the next set is said now.
		if (!move.rows.some((r) => !r.done)) sayNextExercise();
		else if (!move.restSec) sayNextSet();
		const amount = `${row.reps} ${move.timed ? 's' : 'reps'}`;
		const load = row.load && !move.unloaded ? ` at ${row.load} ${unit}` : '';
		showToast(`Logged ${amount}${load}${row.rpe ? `, RPE ${row.rpe}` : ''}.`);
	}
	function startRest(seconds: number) {
		now = Date.now();
		resting = { endsAt: now + seconds * 1000, total: seconds };
	}

	function addSet(move: Ex) {
		const last = move.rows.at(-1);
		move.rows.push({
			key: `${move.exerciseId}-a${crypto.randomUUID()}`,
			requestId: crypto.randomUUID(),
			reps: last?.reps ?? '',
			load: last?.load ?? '',
			rpe: '',
			done: false,
			saving: false
		});
	}
	function removeSet(move: Ex, row: Row) {
		move.rows = move.rows.filter((r) => r !== row);
		active = null;
	}

	// ---- Guide, add and swap sheets ----
	let guideOpen = $state(false);
	let guideIndex = $state<number | null>(null);
	const guide = $derived(guideIndex === null ? null : data.exercises[guideIndex]);
	function openGuide(event: MouseEvent, move: Ex) {
		if (move.guide === null) return; // added exercises open their library page instead
		event.preventDefault();
		guideIndex = move.guide;
		guideOpen = true;
	}

	// The "…" sheet: guide, swap or remove one exercise. Swap and remove wait until nothing is logged.
	let actionsOpen = $state(false);
	let actionId = $state<string | null>(null);
	const actionsFor = $derived(exercises.find((e) => e.exerciseId === (actionId ?? data.selected)) ?? null);
	const actionsLocked = $derived(!!actionsFor?.rows.some((r) => r.done));
	function openActions(move: Ex) {
		actionId = move.exerciseId;
		actionsOpen = true;
	}
	function guideFromActions(event: MouseEvent) {
		if (!actionsFor) return;
		actionsOpen = false;
		openGuide(event, actionsFor);
	}
	function swapFromActions() {
		if (!actionsFor) return;
		actionsOpen = false;
		openPicker(actionsFor);
	}
	type Found = { id: string; name: string; primaryAreas: readonly string[]; thumbnailUrl: string | null };
	let pickerOpen = $state(false);
	let pickerTarget = $state<string | null>(null);
	const swapFor = $derived(exercises.find((e) => e.exerciseId === (pickerTarget ?? data.picking?.swap?.exerciseId)) ?? null);
	let draftQuery = $state<string | null>(null);
	const query = $derived(draftQuery ?? data.picking?.query ?? '');
	let foundResults = $state<Found[] | null>(null);
	const results = $derived(foundResults ?? data.picking?.results ?? []);
	let searching = $state(false);
	let searchTimer: ReturnType<typeof setTimeout> | undefined;
	let searchRequest: AbortController | undefined;

	function openPicker(swap: Ex | null) {
		pickerTarget = swap?.exerciseId ?? 'add';
		draftQuery = '';
		foundResults = [];
		pickerOpen = true;
		void search();
	}

	async function search() {
		searchRequest?.abort();
		const controller = new AbortController();
		searchRequest = controller;
		searching = true;
		const params = new URLSearchParams();
		if (query.trim()) params.set('q', query.trim());
		else if (swapFor?.areas[0]) params.set('muscle', swapFor.areas[0]);
		try {
			const response = await fetch(`/train/exercises/search?${params}`, { signal: controller.signal });
			const items = response.ok ? ((await response.json()) as Found[]) : [];
			if (!controller.signal.aborted) foundResults = items;
		} catch {
			if (!controller.signal.aborted) foundResults = [];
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
			const fields = Object.fromEntries(
				Array.from(new FormData(event.currentTarget as HTMLFormElement), ([key, value]) => [key, String(value)])
			);
			const result = await postAction(actionUrl('edit'), fields);
			if (result.type !== 'success') {
				const message = result.type === 'failure' ? result.data?.message : null;
				if (result.type === 'failure' && result.status === 409) await invalidate('coach:workout');
				showToast(typeof message === 'string' ? message : "Couldn't change the workout. Try again.");
				return;
			}
			pickerOpen = false;
			actionsOpen = false;
			await invalidate('coach:workout');
		} finally {
			editing = false;
		}
	}

	const doneRows = $derived(exercises.flatMap((e) => e.rows.filter((r) => r.done)));
	const fmt = (n: number) => new Intl.NumberFormat('en-US').format(Math.round(n));
	const thumbOf = (move: Ex) => (move.guide !== null ? data.exercises[move.guide]?.guide?.thumbnailUrl : null) ?? null;
	const prevText = (move: Ex, i: number) => {
		const prev = move.previous[i];
		const value = metric(prev, move.timed);
		if (!prev || value == null) return '—';
		if (move.timed) return prev.loadLb !== null ? `${value} s × ${fromLb(prev.loadLb, unit)}` : `${value} s`;
		return prev.loadLb !== null ? `${value} × ${fromLb(prev.loadLb, unit)}` : `${value} reps`;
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
		{@const finished = data.session.finishedAt ? new Date(data.session.finishedAt) : null}
		{@const doneIds = new Set(summary.exercises.map((e) => e.exerciseId))}
		{@const worked = [...new Set(data.session.workout.exercises.filter((e) => doneIds.has(e.exerciseId)).flatMap((e) => e.primaryAreas))]}
		<header class="pc-navbar done-bar">
			<a class="pc-iconbtn" href="/" aria-label="Close"><X size={22} aria-hidden="true" /></a>
			<span class="pc-navbar__title">Workout complete</span>
		</header>
		<section class="completed" aria-labelledby="done-h">
			{#if finished}
				<p class="pc-caption center">
					Completed {clockTime(finished)} · {Math.max(
						1,
						Math.round((finished.getTime() - startedAt) / 60000)
					)} min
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
			{#if summary.exercises.length}
				<ul class="pc-card is-flush pc-list logged" aria-label="Logged">
					{#each summary.exercises as e (e.exerciseId)}
						<li class="pc-row">
							<span class="pc-row__body">
								<span class="pc-row__title">{e.name}</span>
								<span class="pc-row__sub pc-num"
									>{e.sets} {e.sets === 1 ? 'set' : 'sets'}{e.reps ? ` · ${e.reps} reps` : ''}{e.durationSec ? ` · ${e.durationSec} s held` : ''}</span
								>
							</span>
						</li>
					{/each}
				</ul>
			{/if}
			<div class="done-actions">
				<a class="pc-btn pc-btn--lg pc-btn--primary" href="/">Done</a>
				<a class="pc-btn pc-btn--lg pc-btn--plain" href="/train/history">History</a>
			</div>
		</section>
	{:else}
		<header class="pc-sesbar">
			<a class="pc-iconbtn" href="/train" aria-label="Minimize workout"><X size={22} aria-hidden="true" /></a>
			<CueToggle />
			<div class="ses-title">
				<span class="pc-sesbar__clock" aria-label="Elapsed {clock(elapsed)}">{clock(elapsed)}</span>
				<h1 class="pc-row__meta">{data.session.workout.title} · {focus + 1} of {exercises.length}</h1>
			</div>
			{#if mounted}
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
					aria-current={i === focus ? 'step' : undefined}
					aria-label="{move.name}{allDone ? ', done' : ''}"
					data-sveltekit-replacestate
					data-sveltekit-noscroll
					onclick={(e) => pick(e, i)}
				>
					{@render thumb(thumbOf(move), 18)}
				</a>
			{/each}
		</nav>
		{#if form?.message}<p class="end-note" role="alert">{form.message}</p>{/if}

		{#if ex}
			{@const g = ex.guide !== null ? data.exercises[ex.guide]?.guide : null}
			{@const clip = g?.media.find((m) => m.kind === 'video3d')}
			{@const photo = g?.media.find((m) => m.kind === 'image')}
			<section class="move" aria-labelledby="move-h">
				<div class="move-head">
					<div>
						<h2 class="pc-title" id="move-h">{ex.name}</h2>
						<p class="pc-callout">
							{nextRow >= 0 ? `Set ${nextRow + 1} of ${ex.rows.length}` : 'All sets logged'} · target {ex.target}{ex.timed ? '' : ''}
						</p>
						{#if data.exercises[ex.guide ?? -1]?.planned.lighterLoadNote}
							<p class="pc-footnote">{data.exercises[ex.guide ?? -1].planned.lighterLoadNote}</p>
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
				{:else if photo && photo.kind === 'image'}
					<img class="pc-media photo" src={photo.url} alt="{ex.name} demonstration" loading="lazy" />
				{:else}
					<a class="pc-btn pc-btn--sm guide-link" href="/train/exercises/{ex.exerciseId}" onclick={(e) => openGuide(e, ex)}
						><BookOpen size={16} aria-hidden="true" />How to do it</a
					>
				{/if}
				{#if entering && (clip || photo)}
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
						{#each ex.rows as row, i (row.key)}
							{@const formId = `set-${row.key}`}
							{@const isTarget = entering && target?.row === i}
							<div class="row" role="row" data-set>
								<span role="cell"
									><span class="pc-circle" class:is-done={row.done} class:is-cur={!row.done && i === nextRow}>{i + 1}</span></span
								>
								<span role="cell" class="pc-setprev">{prevText(ex, i)}</span>
								<span role="cell">
									{#if ex.unloaded}
										<span class="pc-cell is-muted" aria-label="Bodyweight">BW</span>
									{:else}
										<input
											class="pc-cell"
											class:is-active={isTarget && target?.field === 'load'}
											form={formId}
											name="load"
											inputmode={mounted ? 'none' : 'decimal'}
											placeholder="—"
											autocomplete="off"
											aria-label="Load in {loadUnitName(unit)}, set {i + 1}"
											bind:value={row.load}
											readonly={row.done}
											onfocus={(e) => enter(e.currentTarget, i, 'load')}
											onclick={(e) => !entering && enter(e.currentTarget, i, 'load')}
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
										aria-label="{ex.timed ? 'Seconds' : 'Reps'}, set {i + 1}"
										bind:value={row.reps}
										readonly={row.done}
										onfocus={(e) => enter(e.currentTarget, i, 'reps')}
										onclick={(e) => !entering && enter(e.currentTarget, i, 'reps')}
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
										aria-label="RPE, set {i + 1}{row.done ? (row.rpe ? '' : ', not recorded') : ', optional'}"
										bind:value={row.rpe}
										readonly={row.done}
										onfocus={(e) => enter(e.currentTarget, i, 'rpe')}
										onclick={(e) => !entering && enter(e.currentTarget, i, 'rpe')}
									/>
								</span>
								<span role="cell">
									{#if row.done}
										<span class="pc-tick is-on" role="img" aria-label="Set {i + 1} logged"><Check size={16} strokeWidth={3} aria-hidden="true" /></span>
									{:else}
										<form id={formId} method="POST" action={actionUrl('log')} onsubmit={(e) => log(e, ex, row)}>
											<input type="hidden" name="requestId" value={row.requestId} />
											<input type="hidden" name="exerciseId" value={ex.exerciseId} />
											{@render sessionFields()}
											<input type="hidden" name="loadUnit" value={unit} />
											<button class="pc-tick" disabled={row.saving} aria-label="Log set {i + 1}">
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
						{#if ex.rows.at(-1) && !ex.rows.at(-1)?.done && ex.rows.at(-1)?.key.startsWith(`${ex.exerciseId}-a`)}
							<!-- Only sets added in this workout can be removed. -->
							{@const last = ex.rows.at(-1)!}
							<button type="button" class="pc-btn pc-btn--sm pc-btn--plain" onclick={() => removeSet(ex, last)}>Remove added set</button>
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
					<a class="pc-btn" id="finish" class:pc-btn--primary={current < 0} href="#summary">Finish</a>
				</div>
				</div>
			</section>
		{:else}
			<div class="pc-empty">
				<p class="pc-empty__title">No moves left</p>
				<p class="pc-empty__body">Add an exercise or finish the workout.</p>
				<div class="pc-actions">
					<a class="pc-btn" href="{workoutUrl}&picker=add#exercise-picker">Add exercise</a>
					<a class="pc-btn pc-btn--primary" href="#summary">Finish</a>
				</div>
			</div>
		{/if}

		{#if ex && target && entering}
			<Keypad
				bind:height={padHeight}
				hint="{fieldName(target.field)} for set {target.row + 1}{hint}"
				{step}
				decimal={target.field !== 'reps'}
				logLabel="Log set {target.row + 1}"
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

<Sheet id="guide" title={guide?.planned.name ?? 'Exercise'} bind:open={guideOpen}>
	{#if guide?.guide}
		{@const g = guide.guide}
		{@const clip = g.media.find((m) => m.kind === 'video3d')}
		{@const photo = g.media.find((m) => m.kind === 'image')}
		{#if clip && clip.kind === 'video3d'}
			{#key guideIndex}<ClipGuide name={guide.planned.name} url={clip.url} posterUrl={clip.posterUrl} cues={clip.cues} />{/key}
		{:else if photo}
			<img class="pc-media photo" src={photo.url} alt="{guide.planned.name} demonstration" loading="lazy" />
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
		<!-- Clip keyframes are the guide when the catalog has them. -->
		{#if !(clip?.kind === 'video3d' && validCues(clip.cues).length)}
			<Instructions steps={g.instructions} id="guide-how" />
		{/if}
		<p class="pc-section-note">{g.source.attribution || g.source.name} · {g.source.license}</p>
	{/if}
</Sheet>

<Sheet id="exercise-actions" title={actionsFor?.name ?? 'Exercise'} bind:open={actionsOpen}>
	{#if actionsFor}
		<ul class="pc-card is-flush pc-list actions">
			<li>
				<a class="pc-row" href="/train/exercises/{actionsFor.exerciseId}" onclick={guideFromActions}>
					<span class="pc-row__lead"><BookOpen size={20} aria-hidden="true" /></span>
					<span class="pc-row__title">Exercise guide</span>
				</a>
			</li>
			{#if !actionsLocked}
				<li>
					<a
						class="pc-row"
						href="{workoutUrl}&picker={actionsFor.exerciseId}#exercise-picker"
						onclick={(event) => {
							event.preventDefault();
							swapFromActions();
						}}
					>
						<span class="pc-row__lead"><ArrowLeftRight size={20} aria-hidden="true" /></span>
						<span class="pc-row__title">Swap exercise</span>
					</a>
				</li>
				<li>
					<form method="POST" action={actionUrl('edit')} onsubmit={changeExercise}>
						{@render editFields('remove')}
						<input type="hidden" name="exerciseId" value={actionsFor.exerciseId} />
						<button class="pc-row danger" disabled={editing}>
							<span class="pc-row__lead"><Trash2 size={20} aria-hidden="true" /></span>
							<span class="pc-row__title">Remove exercise</span>
						</button>
					</form>
				</li>
			{/if}
		</ul>
		{#if actionsLocked}<p class="pc-section-note">Sets are logged for this exercise, so it stays.</p>{/if}
	{/if}
</Sheet>

<Sheet id="exercise-picker" title={swapFor ? `Swap ${swapFor.name}` : 'Add exercise'} bind:open={pickerOpen}>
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
	</form>
	<ul class="pc-card is-flush pc-list results" aria-busy={searching}>
		{#each results as found (found.id)}
			<li>
				<form method="POST" action="{actionUrl('edit')}&picker={swapFor?.exerciseId ?? 'add'}&q={encodeURIComponent(query)}" onsubmit={changeExercise}>
					{@render editFields(swapFor ? 'swap' : 'add')}
					{#if swapFor}<input type="hidden" name="from" value={swapFor.exerciseId} />{/if}
					<input type="hidden" name={swapFor ? 'to' : 'exerciseId'} value={found.id} />
					<button class="pc-row" disabled={editing || exercises.some((e) => e.exerciseId === found.id)}>
						<span class="pc-thumb is-sm">{@render thumb(found.thumbnailUrl, 16)}</span>
						<span class="pc-row__body">
							<span class="pc-row__title">{found.name}</span>
							<span class="pc-row__sub">{found.primaryAreas.map((a) => areaLabel[a] ?? a).join(', ')}</span>
						</span>
					</button>
				</form>
			</li>
		{:else}
			<li class="pc-row pc-callout">{searching ? 'Searching…' : 'No exercises found.'}</li>
		{/each}
	</ul>
</Sheet>

<Sheet id="summary" title={doneRows.length ? 'Finish workout' : 'End workout'}>
	{#if doneRows.length === 0}
		<p class="pc-callout">No sets logged yet, so there is nothing to keep.</p>
		<form method="POST" action={actionUrl('discard')}>
			{@render sessionFields()}
			<button class="pc-btn pc-btn--lg pc-btn--accent sheet-btn">Discard workout</button>
		</form>
	{:else}
		<p class="pc-callout">{doneRows.length} {doneRows.length === 1 ? 'set' : 'sets'} logged.</p>
		<form method="POST" action={actionUrl('finish')}>
			{@render sessionFields()}
			<button class="pc-btn pc-btn--lg pc-btn--primary sheet-btn">Finish workout</button>
		</form>
	{/if}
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
	.guide {
		position: relative;
		min-width: 0;
	}
	.photo {
		height: auto;
		object-fit: cover;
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
		.entering .move-head .pc-footnote,
		.entering .guide :global(:is(.chips, .cuenow, .pc-media__time, .failed)) {
			display: none;
		}
		.entering .guide {
			grid-area: 1 / 1;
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
		.guide .photo,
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
	.end-note {
		margin-top: var(--space-3);
		color: var(--danger);
		font-weight: 600;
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
	.done-actions {
		display: grid;
		gap: var(--space-2);
		margin-top: var(--space-6);
	}

	/* Sheets */
	.actions .pc-row.danger {
		color: var(--danger);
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
	.results {
		max-height: 50dvh;
		margin-top: var(--space-3);
		overflow-y: auto;
	}
	.sheet-btn {
		margin-top: var(--space-4);
	}
</style>
