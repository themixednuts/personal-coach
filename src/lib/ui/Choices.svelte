<script lang="ts">
	/** A labelled row of choice chips (or a full-width segmented control) inside a plan group. */
	let {
		name,
		label,
		options,
		current,
		multiple = false,
		segmented = false,
		error
	}: {
		name: string;
		label: string;
		options: readonly (readonly [string, string])[];
		/** The checked value (radios) or values (checkboxes). */
		current: string | readonly string[];
		multiple?: boolean;
		segmented?: boolean;
		error?: string;
	} = $props();

	// Several groups can share one field name (e.g. equipment), so the label is part of the id.
	const id = $derived(`${name}-${label}-label`.replace(/[^a-z0-9-]/gi, '-'));
	const checked = (value: string) =>
		typeof current === 'string' ? current === value : current.includes(value);
</script>

<div class="choice-field">
	<span class="row-label" {id}>{label}</span>
	<div class={segmented ? 'pc-seg wide' : 'pc-chips'} role={multiple ? 'group' : 'radiogroup'} aria-labelledby={id}>
		{#each options as [value, text] (value)}
			<label class={segmented ? '' : 'pc-chip'}>
				<input type={multiple ? 'checkbox' : 'radio'} {name} {value} defaultChecked={checked(value)} />
				{text}
			</label>
		{/each}
	</div>
	{#if error}<p class="field-error" role="alert">{error}</p>{/if}
</div>

<style>
	.pc-seg.wide {
		display: flex;
	}
	.pc-seg.wide > label {
		flex: 1;
		min-width: 0;
		padding-inline: var(--space-2);
	}
</style>
