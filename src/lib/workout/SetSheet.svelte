<script lang="ts">
	import { untrack } from 'svelte';
	import SetFields from '#lib/fitness/SetFields.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { sheetAbout } from '#lib/ui/sheet.svelte.js';
	import type { Workout } from './workout.svelte.js';

	/** One set: correct or remove a logged one, add one, or say more about one still to do. */
	let { w }: { w: Workout } = $props();
	const opened = $derived(w.opened);
	const about = $derived(sheetAbout('set'));
	$effect(() => {
		const now = about;
		untrack(() => w.reopenSet(now));
	});
	const title = $derived.by(() => {
		if (!opened) return 'Set';
		if (!opened.label) return `Add a set · ${opened.name}`;
		const which = w.values.kind === 'warmup' ? 'Warm-up' : `Set ${parseInt(opened.label, 10) || ''}`.trim();
		return `${which} · ${opened.name}`;
	});
</script>

<Sheet id="set" {title}>
	{#if opened}
		<!-- A set to do is its own row: what is typed is in it already, and stays. -->
		<form
			class="set-form"
			data-autosave={opened.row && !opened.done ? '' : undefined}
			method="POST"
			action="?/{opened.done ? 'correct' : 'log'}&session={w.session.id}"
			onsubmit={(event) => w.saveSet(event)}
		>
			<input type="hidden" name="workoutSessionId" value={w.session.id} />
			<input type="hidden" name="exerciseId" value={opened.exerciseId} />
			{#if opened.done}
				<input type="hidden" name="id" value={opened.id} />
				<input type="hidden" name="version" value={opened.version} />
			{:else}
				<input type="hidden" name="requestId" value={opened.id} />
			{/if}
			<SetFields
				bind:values={() => w.values, (values) => (w.values = values)}
				timed={opened.timed}
				unloaded={opened.unloaded}
				weighted={opened.weighted}
				unit={w.unit}
			/>
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={w.busy}>{opened.done ? 'Save' : 'Log set'}</button>
		</form>
		{#if opened.done || opened.row?.added}
			<form method="POST" action="?/removeSet&session={w.session.id}" onsubmit={(event) => w.removeSet(event)}>
				<input type="hidden" name="workoutSessionId" value={w.session.id} />
				<input type="hidden" name="exerciseId" value={opened.exerciseId} />
				<input type="hidden" name="id" value={opened.id} />
				<button class="pc-btn pc-btn--lg pc-btn--plain danger" disabled={w.busy}>Remove set</button>
			</form>
		{/if}
	{/if}
</Sheet>

<style>
	.set-form {
		display: grid;
		gap: var(--space-3);
	}
	.danger {
		color: var(--danger);
	}
</style>
