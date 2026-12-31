<script lang="ts">
	import { longAgo } from '#lib/fitness/sets.js';
	import type { Ex } from './rows.js';

	/** Why today's target, and what to mind. */
	let { move, now }: { move: Ex; now: number } = $props();
	/** How to begin with a new move is over once a set of it is done. */
	const begun = $derived(!move.plan.aim && move.rows.some((row) => row.done));
	const gap = $derived(longAgo(move.lastDone, now));
</script>

{#if move.plan.basis && !begun}<p class="basis">{move.plan.basis}</p>{/if}
{#if gap}<p class="pc-footnote">{gap}</p>{/if}
{#if move.plan.lighterLoadNote}<p class="pc-footnote">{move.plan.lighterLoadNote}</p>{/if}

<style>
	.basis {
		max-width: 60ch;
		margin: var(--space-1) 0 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
</style>
