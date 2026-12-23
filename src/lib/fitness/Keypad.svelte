<script lang="ts">
	import { Check, ChevronDown, Delete } from '@lucide/svelte';
	import type { Snippet } from 'svelte';

	/**
	 * The number pad for touch (StSession): it types into the selected cell, and can be put away.
	 * The page leaves room for it through `height`.
	 */
	let {
		hint,
		step,
		decimal,
		logLabel,
		saving = false,
		height = $bindable(0),
		onpress,
		onlog,
		onclose,
		rest
	}: {
		hint: string;
		/** What − and + change the value by. */
		step: number;
		/** Offer a decimal point instead of Clear. */
		decimal: boolean;
		logLabel: string;
		saving?: boolean;
		height?: number;
		onpress: (key: string) => void;
		onlog: () => void;
		onclose: () => void;
		rest?: Snippet;
	} = $props();

	const keys = ['1', '2', '3', 'back', '4', '5', '6', 'less', '7', '8', '9', 'more'];
	const label: Record<string, string> = $derived({ less: `−${step}`, more: `+${step}` });
	const name: Record<string, string> = $derived({ back: 'Delete', less: `Minus ${step}`, more: `Plus ${step}` });
</script>

<div class="pc-keypad" role="group" aria-label="Number keypad" bind:offsetHeight={height}>
	<div class="pc-keypad__hint">
		<span class="hint">{hint}</span>
		{@render rest?.()}
		<button type="button" class="pc-iconbtn hide" onclick={onclose} aria-label="Hide keypad"><ChevronDown size={22} aria-hidden="true" /></button>
	</div>
	{#each keys as key (key)}
		<button type="button" class="pc-key" class:is-side={key in name} onclick={() => onpress(key)} aria-label={name[key]}>
			{#if key === 'back'}<Delete size={20} aria-hidden="true" />{:else}{label[key] ?? key}{/if}
		</button>
	{/each}
	{#if decimal}
		<button type="button" class="pc-key" onclick={() => onpress('.')} aria-label="Decimal point">.</button>
	{:else}
		<button type="button" class="pc-key clear" onclick={() => onpress('clear')}>Clear</button>
	{/if}
	<button type="button" class="pc-key" onclick={() => onpress('0')}>0</button>
	<button type="button" class="pc-key is-go" onclick={onlog} disabled={saving} aria-label={logLabel}
		><Check size={24} strokeWidth={2.5} aria-hidden="true" /></button
	>
</div>

<style>
	.pc-keypad {
		position: fixed;
		right: 0;
		bottom: 0;
		left: 0;
		z-index: 10;
		max-width: 560px;
		margin-inline: auto;
		padding-bottom: max(env(safe-area-inset-bottom, 0px), var(--space-3));
	}
	.pc-keypad__hint {
		padding: 0 0 0 var(--space-2);
	}
	.hint {
		flex: 1;
		min-width: 0;
	}
	.hide {
		margin-block: -4px;
	}
	.pc-key.is-go {
		grid-row: auto;
		grid-column: span 2;
		height: 48px;
		background: var(--ink);
		color: var(--surface);
	}
	.clear {
		font-size: 15px;
		font-weight: 700;
	}
	@media (min-width: 60rem) {
		.pc-keypad {
			left: var(--side-w);
			border-radius: var(--radius-lg) var(--radius-lg) 0 0;
		}
	}
	/* A phone on its side: the pad takes the right half, the sets keep the left. */
	@media (min-width: 36rem) and (max-height: 32rem) {
		.pc-keypad {
			top: calc(56px + var(--safe-top));
			left: auto;
			align-content: start;
			width: 50%;
			overflow-y: auto;
		}
		.pc-key,
		.pc-key.is-go {
			height: 44px;
		}
	}
</style>
