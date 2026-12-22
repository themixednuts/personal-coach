<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';

	/**
	 * Catalog step text for exercises without clip keyframes (StNoClip). The steps have no
	 * timestamps, so their stamps read "—". Long, unedited sets fold into one labelled section.
	 */
	let { steps, id }: { steps: readonly string[]; id: string } = $props();

	const long = $derived(steps.length > 3 || steps.join(' ').length > 360);
</script>

{#snippet rows()}
	<ol class="pc-card is-flush pc-list">
		{#each steps as step, i (i)}
			<li class="pc-row pc-cue">
				<span class="pc-cue__stamp" aria-label="Step {i + 1}, no timestamp">—</span>
				<span class="pc-row__body pc-row__sub">{step}</span>
			</li>
		{/each}
	</ol>
{/snippet}

{#if steps.length}
	<section aria-labelledby="{id}-h">
		{#if long}
			<details class="fold">
				<summary class="pc-sh">
					<span class="pc-sh__title" id="{id}-h">Catalog steps</span>
					<span class="pc-sh__meta">{steps.length}, no timestamps <ChevronRight class="chev" size={16} aria-hidden="true" /></span>
				</summary>
				{@render rows()}
			</details>
		{:else}
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="{id}-h">Catalog steps</h2>
				<span class="pc-sh__meta">no timestamps</span>
			</div>
			{@render rows()}
		{/if}
	</section>
{/if}

<style>
	.pc-row__sub {
		margin: 0;
		color: var(--ink);
	}
	.fold summary {
		list-style: none;
	}
	.fold summary::-webkit-details-marker {
		display: none;
	}
	.pc-sh__meta {
		display: inline-flex;
		align-items: center;
		gap: 4px;
	}
	.fold summary :global(.chev) {
		transition: transform var(--dur) var(--ease);
	}
	.fold[open] summary :global(.chev) {
		transform: rotate(90deg);
	}
</style>
