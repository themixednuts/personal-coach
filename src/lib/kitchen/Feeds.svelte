<script lang="ts">
	/**
	 * How many a dish feeds, when the recipe doesn't say: one tap, by the only one who can know. It
	 * shows what the dish takes most of, to say it from, and suggests no number itself. Works
	 * without JavaScript: the page's `serves` action does the rest.
	 */
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { postAction, problemText } from '#lib/ui/action.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { unfolded } from '#lib/ui/unfolded.js';
	import { Changes, refreshKitchen } from './changes.svelte.js';
	import { takesText } from './groceries.js';

	let {
		recipeId,
		name,
		said = null,
		takes = [],
		query = '',
		onsaid
	}: {
		recipeId: string;
		name: string;
		/** What the owner said before. */
		said?: number | null;
		takes?: Parameters<typeof takesText>[0];
		/** Kept in the address: `&minutes=30`. */
		query?: string;
		onsaid?: () => unknown;
	} = $props();

	const uid = $props.id();
	const usual = [2, 3, 4, 6, 8];
	const other = $derived(said !== null && !usual.includes(said));
	const changes = new Changes();
	const action = $derived(`?/serves${query}`);

	const submit = changes.submit(async ({ message }) => {
		const before = said;
		await onsaid?.();
		showToast(message || 'Saved.', {
			label: 'Undo',
			run: async () => {
				const result = await postAction(`${page.url.pathname}?/serves`, { recipeId, servings: before ?? '' });
				const refreshed = await refreshKitchen();
				if (result.type !== 'success') showToast(problemText(result, refreshed, "Couldn't undo it. Try again."));
			}
		});
	});
</script>

<div class="feeds" role="group" aria-labelledby="{uid}-h">
	<p id="{uid}-h">
		<b>How many does {name} feed?</b>
		<span class="pc-row__meta">{said !== null ? `You said ${said}.` : "The recipe doesn't say."}{takes.length ? ` It takes ${takesText(takes)}.` : ''}</span>
	</p>
	<form class="numbers" method="POST" {action} use:enhance={submit}>
		<input type="hidden" name="recipeId" value={recipeId} />
		{#each usual as servings (servings)}
			<button name="servings" value={servings} aria-pressed={said === null ? undefined : said === servings}>{servings}</button>
		{/each}
	</form>
	<details {...unfolded(other)}>
		<summary>Another number</summary>
		<form class="another" method="POST" {action} use:enhance={submit}>
			<input type="hidden" name="recipeId" value={recipeId} />
			<input class="pc-num" name="servings" type="number" inputmode="numeric" min="1" max="1000" required autocomplete="off" aria-label="How many it feeds" defaultValue={other ? said : ''} />
			<button class="pc-btn">Save</button>
		</form>
	</details>
	{#if changes.problem}<p class="pc-error" role="alert">{changes.problem}</p>{/if}
</div>

<style>
	.feeds {
		display: grid;
		gap: var(--space-2);
	}
	p {
		margin: 0;
	}
	p b,
	p span {
		display: block;
		overflow-wrap: anywhere;
	}
	.numbers {
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
		gap: 6px;
	}
	.numbers button {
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
	.numbers [aria-pressed='true'] {
		background: var(--ink);
		color: var(--surface);
	}
	summary {
		width: fit-content;
		min-height: var(--tap);
		align-content: center;
		color: var(--ink-2);
		font-size: 15px;
		cursor: pointer;
	}
	.another {
		display: flex;
		gap: var(--space-2);
	}
	.another input[type='number'] {
		width: 96px;
		height: var(--tap);
		border: 1px solid var(--line-strong, var(--line));
		border-radius: var(--radius-sm);
		background: var(--surface);
		color: inherit;
		font: inherit;
		text-align: center;
	}
</style>
