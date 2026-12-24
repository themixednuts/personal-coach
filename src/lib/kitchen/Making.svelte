<script lang="ts">
	/**
	 * How much of the recipe is made. In servings when the recipe says what it serves, else as a
	 * part of it. Each button is a form's, so it works without JavaScript too.
	 */
	import { Minus, Plus } from '@lucide/svelte';
	import { measuredText } from './amounts.js';

	let {
		scale,
		servings,
		cookId,
		onmake
	}: {
		/** As shown, which may still be on its way to the server. */
		scale: number;
		/** What the recipe serves. */
		servings: number | null;
		cookId: string;
		onmake: (scale: number) => void;
	} = $props();

	const parts = [0.5, 1, 1.5, 2, 3];
	const made = $derived(servings ? Math.round(servings * scale * 100) / 100 : null);
	const fewer = $derived(Math.ceil((made ?? 0) - 1));
	const more = $derived(Math.floor((made ?? 0) + 1));
	const least = $derived(Math.max(1, Math.ceil((servings ?? 0) / 10)));
	const most = $derived(Math.min(100, (servings ?? 0) * 20));
	const times = (n: number) => `${measuredText({ quantity: n, quantityMax: null, unit: null })}×`;
	function onclick(event: MouseEvent) {
		event.preventDefault();
		const button = event.currentTarget as HTMLButtonElement;
		if (button.getAttribute('aria-disabled') !== 'true') onmake(Number(button.value));
	}
</script>

<form class="pc-card making" method="POST" action="?/make">
	<input type="hidden" name="requestId" value={cookId} />
	{#if servings}
		<span class="label" id="making-h"><b>Servings</b><span class="pc-row__meta">{made === servings ? 'As the recipe is written' : `The recipe makes ${servings}`}</span></span>
		<span class="stepper" role="group" aria-labelledby="making-h">
			<button class="pc-iconbtn is-filled" name="scale" value={fewer / servings} aria-label="One serving fewer" aria-disabled={fewer < least ? 'true' : undefined} {onclick}><Minus size={22} aria-hidden="true" /></button>
			<output class="pc-num" aria-live="polite">{made}</output>
			<button class="pc-iconbtn is-filled" name="scale" value={more / servings} aria-label="One serving more" aria-disabled={more > most ? 'true' : undefined} {onclick}><Plus size={22} aria-hidden="true" /></button>
		</span>
	{:else}
		<span class="label" id="making-h"><b>How much to make</b><span class="pc-row__meta">The recipe doesn’t say what it serves</span></span>
		<span class="parts" role="group" aria-labelledby="making-h">
			{#each parts as part (part)}
				<button name="scale" value={part} aria-pressed={Math.abs(part - scale) < 0.001} {onclick}>{times(part)}</button>
			{/each}
		</span>
	{/if}
</form>

<style>
	.making {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.label {
		flex: 1 1 9rem;
		display: grid;
	}
	.stepper {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.stepper button {
		width: 52px;
		height: 52px;
	}
	.stepper [aria-disabled='true'] {
		opacity: 0.4;
		cursor: not-allowed;
	}
	output {
		min-width: 2.2ch;
		font-size: 26px;
		font-weight: 700;
		text-align: center;
	}
	.parts {
		flex: 1 1 100%;
		display: grid;
		grid-template-columns: repeat(5, minmax(0, 1fr));
		gap: 6px;
	}
	.parts button {
		height: 52px;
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
	.parts [aria-pressed='true'] {
		background: var(--ink);
		color: var(--surface);
	}
</style>
