<script lang="ts" module>
	import type { LoadMode, SetKind, Side } from './sets.js';

	/** One set as it is typed. */
	export type SetValues = {
		kind: SetKind;
		side: Side;
		mode: LoadMode;
		load: string;
		reps: string;
		rpe: string;
	};
</script>

<script lang="ts">
	import type { LoadUnit } from './units.js';

	/** Everything about one set, inside the form that logs or corrects it. */
	let {
		values = $bindable(),
		timed,
		unloaded,
		unit
	}: { values: SetValues; timed: boolean; unloaded: boolean; unit: LoadUnit } = $props();
	const kinds: [SetKind, string][] = [
		['work', 'Working set'],
		['warmup', 'Warm-up']
	];
	const sides: ['' | 'left' | 'right', string][] = [
		['', 'Both sides'],
		['left', 'Left'],
		['right', 'Right']
	];
	const modes: ['' | 'added' | 'assisted', string][] = [
		['', 'Bodyweight'],
		['added', 'Added'],
		['assisted', 'Assisted']
	];
	/** A bodyweight move; also one whose set already has added or assisted weight. */
	const bodyweight = $derived(unloaded || !!values.mode);
</script>

<input type="hidden" name="loadUnit" value={unit} />
<div class="pc-seg" role="group" aria-label="Kind of set">
	{#each kinds as [value, label] (value)}
		<label><input type="radio" name="kind" {value} checked={values.kind === value} onchange={() => (values.kind = value)} />{label}</label>
	{/each}
</div>
<div class="pc-seg" role="group" aria-label="Side">
	{#each sides as [value, label] (value)}
		<label><input type="radio" name="side" {value} checked={(values.side ?? '') === value} onchange={() => (values.side = value || null)} />{label}</label>
	{/each}
</div>
{#if bodyweight}
	<div class="pc-seg" role="group" aria-label="Load">
		{#each modes as [value, label] (value)}
			<label class={value || 'none'}
				><input type="radio" name="loadMode" {value} checked={(values.mode ?? '') === value} onchange={() => (values.mode = value || null)} />{label}</label
			>
		{/each}
	</div>
{/if}
<div class="pc-fields">
	<label class="pc-field load" class:bodyweight>
		<span>{values.mode === 'assisted' ? 'Help' : values.mode === 'added' ? 'Added weight' : 'Load'}</span>
		<input name="load" inputmode="decimal" autocomplete="off" placeholder="—" bind:value={values.load} />
		<span class="pc-field__affix">{unit}</span>
	</label>
	<label class="pc-field">
		<span>{timed ? 'Time' : 'Reps'}</span>
		<input name={timed ? 'durationSec' : 'reps'} inputmode="numeric" autocomplete="off" required placeholder="—" bind:value={values.reps} />
		<span class="pc-field__affix">{timed ? 's' : ''}</span>
	</label>
	<label class="pc-field">
		<span>RPE</span>
		<input name="rpe" inputmode="decimal" autocomplete="off" placeholder="Optional, 1 to 10" bind:value={values.rpe} />
		<span class="pc-field__affix"></span>
	</label>
</div>

<style>
	/* Bodyweight alone has no number to give. By CSS, so it also holds without JavaScript. */
	.pc-seg:has(.none input:checked) + .pc-fields .load.bodyweight {
		display: none;
	}
	.pc-field__affix {
		min-width: 1.25rem;
	}
</style>
