<script lang="ts">
	import { Minus, Plus } from '@lucide/svelte';

	/**
	 * A whole number to tap up and down, or to type. Empty stays empty: it posts '' and shows
	 * `placeholder`. The buttons need JavaScript, so they come with it.
	 */
	let {
		name,
		label,
		value,
		min = 0,
		max,
		start = min,
		placeholder = '-',
		small = false
	}: {
		name: string;
		/** What is counted, for screen readers. */
		label: string;
		value: number | null;
		min?: number;
		max: number;
		/** Where + begins when it is empty. */
		start?: number;
		placeholder?: string;
		small?: boolean;
	} = $props();

	let input = $state<HTMLInputElement>();
	let hydrated = $state(false);
	$effect(() => {
		hydrated = true;
	});

	function step(by: number) {
		if (!input) return;
		const now = input.value === '' ? null : Number(input.value);
		const next = now === null ? start : Math.min(max, Math.max(min, now + by));
		if (next === now) return;
		input.value = String(next);
		input.dispatchEvent(new Event('input', { bubbles: true }));
		input.dispatchEvent(new Event('change', { bubbles: true }));
	}
</script>

<span class="stepper" class:small>
	{#if hydrated}
		<button type="button" onclick={() => step(-1)} aria-label="Fewer: {label}"><Minus size={16} aria-hidden="true" /></button>
	{/if}
	<input
		bind:this={input}
		class="pc-num"
		{name}
		type="number"
		inputmode="numeric"
		autocomplete="off"
		{min}
		{max}
		step="1"
		{placeholder}
		defaultValue={value ?? ''}
		aria-label={label}
		onfocus={(event) => event.currentTarget.select()}
	/>
	{#if hydrated}
		<button type="button" onclick={() => step(1)} aria-label="More: {label}"><Plus size={16} aria-hidden="true" /></button>
	{/if}
</span>

<style>
	.stepper {
		display: inline-flex;
		align-items: center;
		border-radius: var(--radius-full);
		background: var(--surface-2);
	}
	button {
		display: grid;
		place-items: center;
		width: var(--tap);
		height: var(--tap);
		border: 0;
		border-radius: var(--radius-full);
		background: none;
		color: var(--ink);
		cursor: pointer;
	}
	input {
		width: 5rem;
		min-height: var(--tap);
		border: 0;
		border-radius: 8px;
		background: none;
		color: var(--ink);
		font-size: 17px;
		font-weight: 700;
		text-align: center;
		appearance: textfield;
		-moz-appearance: textfield;
	}
	input::placeholder {
		color: var(--ink-3);
		font-size: 14px;
		font-weight: 500;
	}
	input::-webkit-inner-spin-button,
	input::-webkit-outer-spin-button {
		appearance: none;
		margin: 0;
	}
	input:focus-visible {
		outline: 2.5px solid var(--done);
	}
	.small input {
		width: 2rem;
		font-size: 16px;
	}
</style>
