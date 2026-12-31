<script lang="ts">
	import { enhance } from '$app/forms';
	import { Plus } from '@lucide/svelte';
	import { takeAction, taking, type Takeable } from './take.js';

	/** Today's one quiet line: what belongs to this day and wasn't logged yet, a tap each. */
	let { items }: { items: Takeable[] } = $props();
	const back = () => document.querySelector<HTMLElement>('.due button');
</script>

<section class="due" aria-labelledby="due-h">
	<h2 id="due-h"><a href="/food#supplements">Log when you have it</a></h2>
	{#each items as item (item.id)}
		<form method="POST" action={takeAction} use:enhance={taking(back)}>
			<input type="hidden" name="id" value={item.id} />
			<input type="hidden" name="requestId" value={item.requestId} />
			<input type="hidden" name="seen" value={item.taken.length} />
			<input type="hidden" name="from" value="/" />
			<button class="pc-chip" aria-label="Log {item.name}"><Plus size={16} aria-hidden="true" /><span>{item.name}</span></button>
		</form>
	{/each}
</section>

<style>
	.due {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-3);
		padding-inline: var(--space-1);
	}
	h2 {
		margin: 0 var(--space-1) 0 0;
		font-size: 13px;
		line-height: 18px;
		font-weight: 500;
	}
	a {
		display: inline-flex;
		align-items: center;
		min-height: var(--tap);
		color: var(--ink-2);
		text-decoration: none;
	}
	button {
		max-width: 100%;
	}
	span {
		overflow: hidden;
		text-overflow: ellipsis;
	}
</style>
