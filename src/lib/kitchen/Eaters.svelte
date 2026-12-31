<script lang="ts">
	/**
	 * Who dinner is for. It is for one until the owner says otherwise, and how much is made and
	 * bought goes by it. Works without JavaScript: the page's `eaters` action does the rest.
	 */
	import { enhance } from '$app/forms';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { Changes } from './changes.svelte.js';

	let {
		eaters,
		said,
		query = '',
		onsaid
	}: { eaters: number; said: boolean; query?: string; onsaid?: () => unknown } = $props();

	const uid = $props.id();
	const usual = [1, 2, 3, 4, 5, 6];
	const changes = new Changes();
	const submit = changes.submit(async ({ message }) => {
		await onsaid?.();
		showToast(message || 'Saved.');
	});
</script>

<div class="eaters" role="group" aria-labelledby="{uid}-h">
	<p id="{uid}-h">
		<b>How many eat dinner?</b>
		<span class="pc-row__meta">{said ? '' : 'It is planned for one until you say. '}What is cooked and bought goes by this.</span>
	</p>
	<form method="POST" action="?/eaters{query}" use:enhance={submit}>
		{#each usual as count (count)}
			<button name="eaters" value={count} aria-pressed={said ? eaters === count : undefined}>{count === 1 ? 'Just me' : count}</button>
		{/each}
	</form>
	{#if changes.problem}<p class="pc-error" role="alert">{changes.problem}</p>{/if}
</div>

<style>
	.eaters {
		display: grid;
		gap: var(--space-2);
	}
	p {
		margin: 0;
	}
	p b,
	p span {
		display: block;
	}
	form {
		display: grid;
		grid-template-columns: 1.8fr repeat(5, minmax(0, 1fr));
		gap: 6px;
	}
	button {
		height: 48px;
		padding: 0;
		border: 0;
		border-radius: var(--radius-md);
		background: var(--surface-2);
		color: var(--ink);
		font: inherit;
		font-weight: 700;
		text-align: center;
		cursor: pointer;
	}
	[aria-pressed='true'] {
		background: var(--ink);
		color: var(--surface);
	}
</style>
