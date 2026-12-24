<script lang="ts">
	/** A settings row (v2 field inside a card): label on the left, an inline value and unit on the right. */
	let {
		name,
		label,
		value,
		unit = '',
		type = 'number',
		min,
		max,
		step,
		placeholder = '–',
		maxlength,
		grouped = false
	}: {
		name: string;
		label: string;
		value: string;
		unit?: string;
		type?: 'number' | 'text';
		min?: number;
		max?: number;
		step?: number | 'any';
		placeholder?: string;
		maxlength?: number;
		/** Whole numbers with thousands commas ("2,300"); the server action drops the commas. */
		grouped?: boolean;
	} = $props();
	const group = (text: string) => (/^\d+$/.test(text) ? Number(text).toLocaleString('en-US') : text);
</script>

<label class="pc-field field-row">
	<span>{label}</span>
	<input
		{name}
		type={grouped ? 'text' : type}
		inputmode={grouped ? 'numeric' : type === 'number' ? 'decimal' : undefined}
		autocomplete="off"
		min={grouped ? undefined : min}
		max={grouped ? undefined : max}
		step={grouped ? undefined : step}
		{maxlength}
		{placeholder}
		defaultValue={grouped ? group(value) : value}
		onblur={(event) => {
			if (grouped) event.currentTarget.value = group(event.currentTarget.value.replaceAll(',', '').trim());
		}}
		class:pc-num={type === 'number'}
		onfocus={(event) => event.currentTarget.select()}
	/>
	{#if unit}<span class="pc-field__affix unit" aria-hidden="true">{unit}</span>{/if}
</label>

<style>
	/* Inside a settings card the card is the frame, so the row has none until it is focused. */
	.field-row {
		border-radius: 0;
		background: none;
		box-shadow: none;
		padding-right: var(--space-4);
		cursor: text;
	}
	.field-row:focus-within {
		box-shadow: inset 0 0 0 2px var(--ink);
	}
	input {
		font-weight: 700;
		appearance: textfield;
		-moz-appearance: textfield;
	}
	input::-webkit-inner-spin-button,
	input::-webkit-outer-spin-button {
		appearance: none;
		margin: 0;
	}
	.unit {
		min-width: 2rem;
		font-size: 13px;
		font-weight: 600;
	}
</style>
