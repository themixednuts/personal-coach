<script lang="ts">
	/**
	 * A food as it is typed, new or corrected. Only its name is needed. Where the numbers come from
	 * is asked once there are any; what is left blank stays unknown and never becomes 0.
	 */
	type Values = Partial<Record<'name' | 'portion' | 'source' | 'calories' | 'proteinG' | 'fatG' | 'carbsG', string | number | null>>;
	let {
		values = {},
		numbers = true,
		name = $bindable()
	}: {
		values?: Values;
		/** Off when the owner wants no calorie or protein numbers. */
		numbers?: boolean;
		/** The name's field. */
		name?: HTMLInputElement;
	} = $props();
	const sources = [
		{ id: 'packageLabel', label: 'Package label' },
		{ id: 'foodDatabase', label: 'Database' },
		{ id: 'estimate', label: 'Estimate' }
	] as const;
	const amounts = [
		{ id: 'calories', label: 'Energy', unit: 'kcal' },
		{ id: 'proteinG', label: 'Protein', unit: 'g' },
		{ id: 'fatG', label: 'Fat', unit: 'g' },
		{ id: 'carbsG', label: 'Carbs', unit: 'g' }
	] as const;
	const text = (key: keyof Values) => String(values[key] ?? '');
</script>

<div class="food">
	<div class="pc-fields">
		<label class="pc-field">
			<span>Food</span>
			<input bind:this={name} name="name" required maxlength={120} placeholder="Greek yogurt" autocomplete="off" defaultValue={text('name')} />
		</label>
		<label class="pc-field">
			<span>Portion</span>
			<input name="portion" maxlength={80} placeholder="if you know it" autocomplete="off" defaultValue={text('portion')} />
		</label>
	</div>

	<fieldset class="pc-labelled amounts" hidden={!numbers}>
		<legend>In that portion, if you know it</legend>
		<div class="pc-fields">
			{#each amounts as { id, label, unit } (id)}
				<label class="pc-field">
					<span>{label}</span>
					<input class="pc-num" name={id} type="number" inputmode="numeric" min="0" max="65535" step="1" placeholder="–" defaultValue={text(id)} />
					<span class="pc-field__affix unit" aria-hidden="true">{unit}</span>
				</label>
			{/each}
		</div>
		<p class="pc-section-note">Leave unknown blank. Enter 0 only if stated.</p>
	</fieldset>

	<fieldset class="pc-labelled source">
		<legend>Where the numbers are from</legend>
		<div class="pc-seg">
			{#each sources as { id, label } (id)}
				<label><input type="radio" name="source" value={id} required defaultChecked={(values.source ?? 'estimate') === id} />{label}</label>
			{/each}
		</div>
	</fieldset>
</div>

<style>
	.food {
		display: grid;
		gap: var(--space-4);
	}
	fieldset {
		min-width: 0;
		margin: 0;
		padding: 0;
		border: 0;
	}
	/* Nothing to have a source yet. */
	.food:not(:has(.amounts input:not(:placeholder-shown))) .source {
		display: none;
	}
	input[type='number'] {
		appearance: textfield;
		-moz-appearance: textfield;
	}
	input[type='number']::-webkit-inner-spin-button,
	input[type='number']::-webkit-outer-spin-button {
		appearance: none;
		margin: 0;
	}
	.unit {
		min-width: 2rem;
	}
</style>
