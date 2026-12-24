<script lang="ts">
	import { Check, ChevronRight } from '@lucide/svelte';

	type Option = { value: string; label: string; detail?: string };
	type Props = {
		/** Form field name; the chosen option posts as a plain radio value. */
		name: string;
		label: string;
		placeholder: string;
		groups: { label?: string; options: Option[] }[];
		value?: string;
	};

	let { name, label, placeholder, groups, value = '' }: Props = $props();

	// A row that opens in place: no native <select>, and the radios still post without JavaScript.
	/** Only a new answer counts: any refresh of the page hands over the same one again. */
	const given = $derived(value);
	let chosen = $derived(given);
	let open = $state(false);
	const options = $derived(groups.flatMap((g) => g.options));
	const shown = $derived(options.find((o) => o.value === chosen)?.label ?? null);

	function pick(event: Event) {
		chosen = (event.currentTarget as HTMLInputElement).value;
		open = false;
	}
</script>

<details class="picker" bind:open>
	<summary class="pc-field">
		<span>{label}</span>
		<span class="picker-value" class:empty={!shown}>{shown ?? placeholder}</span>
		<ChevronRight class="picker-chevron" size={18} aria-hidden="true" />
	</summary>
	<div class="picker-list" role="radiogroup" aria-label={label}>
		{#each groups as group, g (g)}
			{#if group.label}<p class="picker-group">{group.label}</p>{/if}
			{#each group.options as option (option.value)}
				<label class="picker-option">
					<input type="radio" {name} value={option.value} checked={chosen === option.value} onchange={pick} />
					<span class="picker-text">{option.label}</span>
					{#if option.detail}<span class="picker-detail pc-num">{option.detail}</span>{/if}
					<Check class="picker-check" size={18} aria-hidden="true" />
				</label>
			{/each}
		{/each}
	</div>
</details>

<style>
	.picker {
		overflow: hidden;
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: inset 0 0 0 1.5px var(--line);
	}
	.picker .pc-field {
		box-shadow: none;
	}
	summary {
		cursor: pointer;
		list-style: none;
	}
	summary::-webkit-details-marker {
		display: none;
	}
	summary:focus-visible {
		outline: 2.5px solid var(--done);
		outline-offset: -2px;
	}
	.picker-value {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		text-overflow: ellipsis;
		text-align: end;
	}
	.picker-value.empty {
		color: var(--ink-3);
	}
	summary :global(.picker-chevron) {
		flex: none;
		color: var(--ink-3);
		transition: rotate var(--dur) var(--ease);
	}
	.picker[open] summary :global(.picker-chevron) {
		rotate: 90deg;
	}
	.picker-list {
		display: grid;
		max-height: 16rem;
		overflow-y: auto;
		padding-bottom: var(--space-2);
		box-shadow: inset 0 1px 0 var(--hairline);
	}
	.picker-group {
		padding: var(--space-3) var(--space-4) var(--space-1);
		color: var(--ink-3);
		font-size: 11px;
		font-weight: 700;
		letter-spacing: 0.05em;
		text-transform: uppercase;
	}
	.picker-option {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 2.75rem;
		padding-inline: var(--space-4);
		cursor: pointer;
	}
	.picker-option:has(:focus-visible) {
		outline: 2.5px solid var(--done);
		outline-offset: -2px;
	}
	.picker-option input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.picker-text {
		flex: 1;
		min-width: 0;
	}
	.picker-detail {
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 600;
	}
	.picker-option :global(.picker-check) {
		flex: none;
		color: var(--ink);
		visibility: hidden;
	}
	.picker-option:has(input:checked) :global(.picker-check) {
		visibility: visible;
	}
	.picker-option:has(input:checked) .picker-text {
		font-weight: 600;
	}
	@media (prefers-reduced-motion: reduce) {
		summary :global(.picker-chevron) {
			transition: none;
		}
	}
</style>
