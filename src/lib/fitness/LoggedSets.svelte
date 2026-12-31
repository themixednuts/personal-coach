<script lang="ts">
	import { ChevronRight, Plus } from '@lucide/svelte';
	import { setLabels, setText, type SetNumbers } from './sets.js';
	import type { LoadUnit } from './units.js';

	/** A workout's sets by exercise. With `edit` each one opens to be corrected, and `new` adds one. */
	type Logged = SetNumbers & { id: string; rpe: number | null };
	type Move<S> = { exerciseId: string; name: string; sets: readonly S[] };
	let {
		moves,
		unit,
		edit
	}: {
		moves: readonly Move<Logged>[];
		unit: LoadUnit;
		edit?: { href: (exerciseId: string, id: string) => string; open: (event: MouseEvent, exerciseId: string, id: string) => void };
	} = $props();
</script>

{#snippet line(set: Logged, label: string)}
	<span class="pc-circle" class:warmup={set.kind === 'warmup'} aria-hidden="true">{label}</span>
	<span class="pc-sr"
		>{set.kind === 'warmup' ? 'Warm-up' : `Set ${parseInt(label, 10)}`}{set.side ? `, ${set.side} side` : ''}:</span
	>
	<span class="pc-num">{setText(set, unit)}</span>
	{#if set.rpe !== null}<span class="pc-row__meta pc-num">RPE {set.rpe}</span>{/if}
{/snippet}

<ul class="pc-card is-flush pc-list">
	{#each moves as move (move.exerciseId)}
		{@const labels = setLabels(move.sets)}
		<li class="move">
			<a class="pc-row__title name" href="/train/exercises/{move.exerciseId}">{move.name}</a>
			<ol>
				{#each move.sets as set, i (set.id)}
					<li>
						{#if edit}
							<a class="set" href={edit.href(move.exerciseId, set.id)} onclick={(event) => edit.open(event, move.exerciseId, set.id)}>
								{@render line(set, labels[i])}
								<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
							</a>
						{:else}
							<div class="set">{@render line(set, labels[i])}</div>
						{/if}
					</li>
				{/each}
			</ol>
			{#if edit}
				<a
					class="pc-btn pc-btn--sm pc-btn--plain add"
					href={edit.href(move.exerciseId, 'new')}
					aria-label="Add a set of {move.name}"
					onclick={(event) => edit.open(event, move.exerciseId, 'new')}><Plus size={16} aria-hidden="true" />Add set</a
				>
			{/if}
		</li>
	{/each}
</ul>

<style>
	.move {
		padding: 0 var(--space-4) var(--space-2);
	}
	.name {
		display: flex;
		align-items: center;
		min-height: var(--tap);
		text-decoration: none;
	}
	.name:hover {
		text-decoration: underline;
	}
	.set {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 38px;
		color: inherit;
		font-size: 15px;
		font-weight: 600;
		text-decoration: none;
	}
	a.set {
		min-height: 44px;
		margin-inline: calc(var(--space-2) * -1);
		padding-inline: var(--space-2);
		border-radius: var(--radius-sm);
	}
	a.set:hover {
		background: var(--surface-2);
	}
	.set .pc-row__meta {
		margin: 0 0 0 auto;
	}
	.set :global(.pc-row__chev) {
		margin-left: auto;
	}
	.set .pc-row__meta + :global(.pc-row__chev) {
		margin-left: 0;
	}
	.add {
		margin-left: calc(var(--space-2) * -1);
	}
	.warmup {
		background: none;
		box-shadow: inset 0 0 0 1.5px var(--line);
	}
</style>
