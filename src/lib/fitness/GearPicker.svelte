<script lang="ts">
	import { Check, ChevronDown } from '@lucide/svelte';
	import type { Location } from '#lib/server/plan.js';
	import { unfolded } from '#lib/ui/unfolded.js';
	import Stepper from '#lib/ui/Stepper.svelte';
	import GearDrawing from './GearDrawing.svelte';
	import SizePicker from './SizePicker.svelte';
	import { bandLevels, piecesOf, readSizes, sizesEffect, type SizedKind, type Unit } from './gear.js';
	import { placeEquipmentLabel } from './labels.js';

	/**
	 * What is at a place: tap it from drawings, then tap what it weighs (StGear). The weights of a
	 * piece show while it is picked, by CSS, so the whole picker works without JavaScript.
	 */
	let { place, unit }: { place: Location; unit: Unit } = $props();

	const usual = ['kettlebell', 'dumbbells', 'pullUpBar', 'yogaMat', 'bench', 'sturdyChair', 'bands', 'barbell', 'squatRack'];
	const rest = ['weightedVest', 'ezBar', 'plasticBarbell', 'medicineBall', 'exerciseBall', 'foamRoll', 'cableStation', 'machine'];
	const bars: [SizedKind, string][] = [
		['barbell', 'Barbell'],
		['ezBar', 'EZ bar'],
		['plasticBarbell', 'Plastic barbell']
	];
	const has = (id: string) => place.equipment.includes(id);
	const range = $derived(place.sizes.dumbbellRange);

	// What the picked weights do to the plan, as they are picked.
	let root = $state<HTMLElement>();
	let live = $state<Location['sizes'] | null>(null);
	const sizes = $derived(live ?? place.sizes);
	function changed() {
		const form = root?.closest('form');
		if (form) live = readSizes(new FormData(form), place.sizes) ?? live;
	}
</script>

{#snippet tile(id: string)}
	<label class="tile">
		<input type="checkbox" name="equipment" value={id} defaultChecked={has(id)} />
		<span class="mark"><Check size={14} strokeWidth={3} aria-hidden="true" /></span>
		<GearDrawing {id} />
		<span class="name">{placeEquipmentLabel[id]}</span>
	</label>
{/snippet}

<div class="picker" bind:this={root} onchange={changed}>
	<div class="layout">
	<div class="what">
	<div class="tiles" role="group" aria-label="Gear">
		{#each usual as id (id)}{@render tile(id)}{/each}
	</div>
	<details class="more" {...unfolded(rest.some(has))}>
		<summary>More gear <ChevronDown size={18} aria-hidden="true" /></summary>
		<div class="tiles" role="group" aria-label="More gear">
			{#each rest as id (id)}{@render tile(id)}{/each}
		</div>
	</details>
	</div>

	<div class="weights">
		<div class="pc-card weigh for-kettlebell">
			<SizePicker kind="kettlebell" label="Kettlebells" pieces={place.sizes.kettlebells} {unit} />
			<p class="effect" aria-live="polite">{sizesEffect('kettlebell', sizes)}</p>
		</div>
		<div class="pc-card weigh for-dumbbells">
			<SizePicker kind="dumbbells" label="Dumbbells" pieces={place.sizes.dumbbells} {unit} />
			<label class="switch">
				<span>Adjustable handles</span>
				<input class="pc-switch" type="checkbox" role="switch" name="range" defaultChecked={!!range} />
			</label>
			<div class="range">
				<label><span>Lightest</span><input class="pc-num" name="range:min" inputmode="decimal" autocomplete="off" defaultValue={range?.min ?? 5} /></label>
				<label><span>Heaviest</span><input class="pc-num" name="range:max" inputmode="decimal" autocomplete="off" defaultValue={range?.max ?? ''} /></label>
				<label><span>Goes up by</span><input class="pc-num" name="range:step" inputmode="decimal" autocomplete="off" defaultValue={range?.step ?? 5} /></label>
				<label
					><span>Unit</span><select name="range:unit"
						>{#each ['lb', 'kg'] as each (each)}<option value={each} selected={(range?.unit ?? unit) === each}>{each}</option>{/each}</select
					></label
				>
				<div class="handles"><span>Handles</span><Stepper small name="range:count" label="Handles" min={1} max={40} value={range ? range.count : 2} /></div>
			</div>
			<p class="effect" aria-live="polite">{sizesEffect('dumbbells', sizes)}</p>
		</div>
		{#each bars as [kind, label] (kind)}
			<div class="pc-card weigh for-{kind}">
				<SizePicker {kind} label="{label}, empty" pieces={piecesOf(kind, place.sizes)} {unit} />
			</div>
		{/each}
		<div class="pc-card weigh for-plates">
			<SizePicker kind="plates" label="Plates" pieces={place.sizes.plates} {unit} />
		</div>
		<fieldset class="pc-card weigh for-bands">
			<legend class="pc-sr">Bands</legend>
			<span class="title" aria-hidden="true">Bands</span>
			<div class="pc-chips">
				{#each Object.entries(bandLevels) as [level, label] (level)}
					<label class="pc-chip"
						><input type="checkbox" name="bands" value={level} defaultChecked={place.sizes.bands.some((b) => b === level)} />{label}</label
					>
				{/each}
			</div>
		</fieldset>
		<div class="pc-card weigh for-weightedVest">
			<SizePicker kind="weightedVest" label="Vest, fully loaded" pieces={piecesOf('weightedVest', place.sizes)} {unit} />
		</div>
	</div>
	</div>
</div>

<style>
	.picker {
		container-type: inline-size;
	}
	.layout,
	.what,
	.weights {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-content: start;
		gap: var(--space-4);
	}
	@container (min-width: 56rem) {
		.layout {
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: var(--space-5);
		}
	}
	.tiles {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(6rem, 1fr));
		gap: var(--space-2);
	}
	.tile {
		position: relative;
		display: grid;
		justify-items: center;
		align-content: center;
		gap: var(--space-2);
		min-height: 6.75rem;
		padding: var(--space-3) var(--space-1);
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: var(--shadow-card);
		color: var(--ink-2);
		text-align: center;
		cursor: pointer;
	}
	.tile input {
		position: absolute;
		opacity: 0;
		pointer-events: none;
	}
	.name {
		color: var(--ink);
		font-size: 13px;
		line-height: 16px;
		font-weight: 600;
	}
	.mark {
		position: absolute;
		top: 8px;
		right: 8px;
		display: none;
		place-items: center;
		width: 20px;
		height: 20px;
		border-radius: var(--radius-full);
		background: var(--ink);
		color: var(--surface);
	}
	.tile:has(input:checked) {
		box-shadow: inset 0 0 0 2px var(--ink);
		color: var(--ink);
	}
	.tile:has(input:checked) .mark {
		display: grid;
	}
	.tile:has(input:focus-visible) {
		outline: 2.5px solid var(--done);
		outline-offset: 2px;
	}
	.more > summary {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
		min-height: var(--tap);
		padding-inline: var(--space-1);
		color: var(--done);
		font-weight: 600;
		cursor: pointer;
		list-style: none;
	}
	.more > summary::-webkit-details-marker {
		display: none;
	}
	.more[open] > summary > :global(svg) {
		transform: rotate(180deg);
	}
	.weigh {
		display: none;
		gap: var(--space-3);
		min-width: 0;
		margin: 0;
		border: 0;
	}
	.picker:has(input[value='kettlebell']:checked) .for-kettlebell,
	.picker:has(input[value='dumbbells']:checked) .for-dumbbells,
	.picker:has(input[value='barbell']:checked) .for-barbell,
	.picker:has(input[value='ezBar']:checked) .for-ezBar,
	.picker:has(input[value='plasticBarbell']:checked) .for-plasticBarbell,
	.picker:has(input:is([value='barbell'], [value='ezBar'], [value='plasticBarbell']):checked) .for-plates,
	.picker:has(input[value='bands']:checked) .for-bands,
	.picker:has(input[value='weightedVest']:checked) .for-weightedVest {
		display: grid;
	}
	.title {
		font-size: 16px;
		font-weight: 700;
	}
	.effect {
		margin: 0;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.effect:empty {
		display: none;
	}
	.switch {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		min-height: var(--tap);
		font-weight: 600;
		cursor: pointer;
	}
	.range {
		display: none;
		grid-template-columns: repeat(auto-fit, minmax(7rem, 1fr));
		gap: var(--space-3);
	}
	.weigh:has(input[name='range']:checked) .range {
		display: grid;
	}
	.range > label,
	.handles {
		display: grid;
		justify-items: start;
		gap: var(--space-1);
		color: var(--ink-2);
		font-size: 13px;
		font-weight: 500;
	}
	.range > label > input,
	.range > label > select {
		width: 100%;
		min-height: var(--tap);
		padding: 0 var(--space-3);
		border: 0;
		border-radius: var(--radius-sm);
		background: var(--surface-2);
		color: var(--ink);
		font: inherit;
		font-size: 16px;
		font-weight: 600;
	}
</style>
