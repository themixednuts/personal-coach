<script lang="ts">
	import { Watch } from '@lucide/svelte';
	import { tick } from 'svelte';
	import Keypad from '#lib/fitness/Keypad.svelte';
	import ActionsSheet from '#lib/workout/ActionsSheet.svelte';
	import Dock from '#lib/workout/Dock.svelte';
	import DoneView from '#lib/workout/DoneView.svelte';
	import FinishSheet from '#lib/workout/FinishSheet.svelte';
	import GuideSheet from '#lib/workout/GuideSheet.svelte';
	import MoveStrip from '#lib/workout/MoveStrip.svelte';
	import MoveView from '#lib/workout/MoveView.svelte';
	import PickerSheet from '#lib/workout/PickerSheet.svelte';
	import RoundView from '#lib/workout/RoundView.svelte';
	import { rowName } from '#lib/workout/rows.js';
	import SessionBar from '#lib/workout/SessionBar.svelte';
	import SetSheet from '#lib/workout/SetSheet.svelte';
	import { liveWorkout } from '#lib/workout/going.svelte.js';
	import { Workout } from '#lib/workout/workout.svelte.js';
	import { timer } from '#lib/workout/live.js';
	import type { PageProps } from './$types.js';

	/**
	 * A workout (StSession, StRest, StDone): one move at a time, or one round of a superset, and at
	 * the bottom the one thing to do now. Touch types on a number keypad, a mouse and keyboard in the
	 * cells. Without JavaScript the strip is links (`?ex=`), the cells are plain inputs and each
	 * button posts its form.
	 */
	let { data, form }: PageProps = $props();
	const w = new Workout(() => data, liveWorkout());

	// The row being filled in stays above the keypad.
	$effect(() => {
		const { target, padHeight } = w;
		if (!w.entering || !target || !padHeight) return;
		const { id } = target.row;
		void tick().then(() => {
			const row = document.querySelector(`[data-row="${id}"]`)?.getBoundingClientRect();
			const pad = document.querySelector('.pc-keypad')?.getBoundingClientRect();
			if (!row || !pad) return;
			const sideways = pad.left > row.left;
			const bottom = (sideways ? innerHeight : pad.top) - 12;
			const top = 56 + 8;
			const by = row.top < top ? row.top - top : Math.max(0, row.bottom - bottom);
			if (by) window.scrollBy({ top: by });
		});
	});

	/** What the keypad fills in: "Reps for set 2 · today's target". */
	const hint = $derived.by(() => {
		if (!w.target) return '';
		const { move, row, field, label } = w.target;
		const what = field === 'load' ? `Load (${w.unit})` : field === 'rpe' ? 'RPE' : move.timed ? 'Seconds' : 'Reps';
		const whose = (w.block?.length ?? 0) > 1 ? move.name : rowName(row, label).toLowerCase();
		const from =
			field === 'rpe' ? ' · optional, 1 to 10' : row.touched || !row[field] ? '' : move.plan.aim ? " · today's target" : w.before(move, row) ? ' · prefilled from last time' : '';
		return `${what} for ${whose}${from}`;
	});
	const together = $derived((w.block?.length ?? 0) > 1);
	/** The rows know of a set as soon as it is logged. */
	const begun = $derived(w.exercises.some((move) => move.rows.some((row) => row.done)));
</script>

<svelte:head><title>{data.session.workout.title} · Workout</title></svelte:head>

<svelte:window
	onpointerdowncapture={(event) => {
		w.pointer = event.pointerType;
		w.touch();
	}}
	onkeydown={(event) => {
		w.pointer = '';
		w.touch();
		if (event.key === 'Escape' && w.entering) w.closePad();
	}}
/>

<div class="workout" class:entering={w.entering} style:--pad="{w.entering ? w.padHeight : 0}px">
	{#if data.session.summary}
		<DoneView {w} summary={data.session.summary} message={form?.message} />
	{:else}
		<SessionBar {w} />
		<MoveStrip {w} />
		{#if form?.message}<p class="pc-error" role="alert">{form.message}</p>{/if}
		{#if data.session.workout.watchTip && !begun}
			<p class="watch pc-footnote">
				<Watch size={16} aria-hidden="true" />On your Watch, start Traditional Strength Training in the Workout app. It then measures your heart rate the whole time.
			</p>
		{/if}
		{#if !w.block}
			<div class="pc-empty">
				<p class="pc-empty__title">No moves left</p>
				<p class="pc-empty__body">Add an exercise or finish the workout.</p>
				<div class="pc-actions">
					<a class="pc-btn" href="{w.url}&picker=add#exercise-picker" data-about="add">Add exercise</a>
				</div>
			</div>
		{:else if together}
			<RoundView {w} block={w.block} />
		{:else}
			<MoveView {w} move={w.block[0]} />
		{/if}
		<Dock {w} />

		{#if w.target && w.entering}
			{@const { move, row, label, field } = w.target}
			<Keypad
				bind:height={w.padHeight}
				{hint}
				step={w.step}
				decimal={field !== 'reps'}
				logLabel={together ? 'Done' : `Log ${rowName(row, label).toLowerCase()}`}
				saving={row.saving}
				onpress={w.press}
				onlog={() => (together ? w.closePad() : void w.log([{ move, row }]))}
				onclose={w.closePad}
			>
				{#snippet rest()}
					{#if w.stand.rest}<span class="pc-num">Rest {timer(w.stand.rest.passed)}</span>{/if}
				{/snippet}
			</Keypad>
		{/if}
	{/if}
</div>

<GuideSheet {w} />
<ActionsSheet {w} />
<SetSheet {w} />
<PickerSheet {w} />
<FinishSheet {w} />

<style>
	.workout {
		display: flex;
		flex-direction: column;
		max-width: 44rem;
		min-height: 100dvh;
		margin-inline: auto;
		padding: 0 var(--space-4) var(--pad, 0px);
	}
	.pc-error {
		margin-top: var(--space-3);
	}
	/* What gets the focus stays clear of the bar at the bottom. */
	.workout :global(:is(a, button, input)) {
		scroll-margin-bottom: 200px;
	}
	.workout > :global(section) {
		padding-bottom: var(--space-6);
	}
	.watch {
		display: flex;
		gap: var(--space-2);
		max-width: 60ch;
		margin-top: var(--space-3);
	}
	.watch :global(svg) {
		flex: none;
		margin-top: 1px;
	}
	/* The keypad needs the room, and has its own button to log. */
	.entering .watch,
	.entering :global(.dock) {
		display: none;
	}
	@media (min-width: 48rem) {
		.workout {
			max-width: calc(var(--page-w) + 2 * var(--space-8));
			margin-inline: 0;
			padding-inline: var(--space-8);
		}
	}
	/* A phone on its side: the pad has the right half. */
	@media (min-width: 36rem) and (max-height: 32rem) {
		.workout.entering {
			padding-right: calc(50% + var(--space-3));
			padding-bottom: var(--space-6);
		}
	}
</style>
