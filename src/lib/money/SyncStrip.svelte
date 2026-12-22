<script lang="ts">
	/**
	 * Changes kept here and not in the budget: cash entries needing details, writes waiting to sync,
	 * and refused replays to review. None of them is in any balance.
	 */
	import { ChevronRight, CloudOff } from '@lucide/svelte';
	import type { OutboxCounts } from '#lib/server/money/contracts.js';

	let { counts }: { counts: OutboxCounts } = $props();
	const parts = $derived(
		[
			counts.needsDetails ? `${counts.needsDetails} cash ${counts.needsDetails === 1 ? 'entry needs' : 'entries need'} details` : null,
			counts.waiting ? `${counts.waiting} waiting to sync` : null,
			counts.review ? `${counts.review} to review` : null
		].filter(Boolean)
	);
</script>

{#if parts.length}
	<a class="pc-card strip" href="/money/sync" data-review={counts.review > 0 || undefined}>
		<CloudOff size={18} aria-hidden="true" />
		<span class="body">
			<span class="title">{parts.join(' · ')}</span>
			<span class="pc-row__meta">Not in your budget or any balance yet.</span>
		</span>
		<ChevronRight size={18} aria-hidden="true" />
	</a>
{/if}

<style>
	.strip {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		margin-top: var(--space-3);
		color: var(--ink);
		text-decoration: none;
	}
	.strip[data-review] {
		box-shadow: inset 0 0 0 1.5px var(--accent);
	}
	.body {
		display: grid;
		flex: 1;
		min-width: 0;
	}
	.title {
		font-weight: 650;
	}
</style>
