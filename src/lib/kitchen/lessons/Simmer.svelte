<script lang="ts">
	import { potFoods, readPot, readWater, waterHeat, type PotFood } from './model.js';
	import Pot from './Pot.svelte';
	import Scene from '#lib/lessons/Scene.svelte';
	import Scrub from '#lib/lessons/Scrub.svelte';

	let { level }: { level: 2 | 3 } = $props();

	let burner = $state(0.1);
	let lid = $state(false);
	const stops = [0.1, 0.45, 0.95];
	/** Poaching heat has bubbles on the bottom of the pot, so these start a little higher. */
	const underStops = [0.22, 0.45, 0.95];

	const names: Record<PotFood, string> = { potatoes: 'Potatoes', pasta: 'Pasta', egg: 'Poached egg' };
	let food = $state<PotFood>('potatoes');
	let under = $state(0.95);
</script>

	<Scene
		title="Watch the bubbles"
		{level}
		tint="blue"
		moving
		now={{ burner, lid }}
		reading={readWater(burner, lid)}
		frames={[
			{ show: { burner: 0.1, lid: false }, reading: readWater(0.1, false) },
			{ show: { burner: 0.45, lid: false }, reading: readWater(0.45, false) },
			{ show: { burner: 0.95, lid: false }, reading: readWater(0.95, false) },
			{ show: { burner: 0.95, lid: true }, reading: readWater(0.95, true) }
		]}
	>
		{#snippet picture(now, label, time)}<Pot burner={now.burner} heat={waterHeat(now.burner, now.lid)} lid={now.lid} {time} {label} />{/snippet}
		{#snippet controls()}
			<Scrub bind:value={burner} label="Burner" from="Low" to="High" says={readWater(burner, lid).title} {stops} />
			<label class="lid"><span>Lid on</span><input class="pc-switch" type="checkbox" role="switch" bind:checked={lid} /></label>
		{/snippet}
	</Scene>

	<Scene
		title="Match the bubbles to the food"
		{level}
		tint="blue"
		moving
		now={{ food, heat: under }}
		reading={{ ...readPot(food, under), id: `${food}-${readPot(food, under).id}` }}
		frames={potFoods.flatMap((f) =>
			underStops.flatMap((heat) => {
				const r = readPot(f, heat);
				return heat === 0.95 || r.tone === 'right' ? [{ show: { food: f, heat }, reading: { ...r, id: `${f}-${r.id}`, word: `${names[f]}: ${r.word.toLowerCase()}` } }] : [];
			})
		)}
	>
		{#snippet picture(now, label, time)}<Pot burner={now.heat} heat={now.heat} food={now.food} {time} {label} />{/snippet}
		{#snippet controls()}
			<div class="pc-seg" role="group" aria-label="What’s in the pot">
				{#each potFoods as f (f)}<button type="button" aria-pressed={food === f} onclick={() => (food = f)}>{names[f]}</button>{/each}
			</div>
			<Scrub bind:value={under} label="Burner" from="Low" to="High" says={readPot(food, under).title} stops={underStops} />
		{/snippet}
	</Scene>

<section class="pc-card">
	<svelte:element this={`h${level}`} class="pc-headline">“Bring to a boil, then simmer”</svelte:element>
	<p class="pc-callout">Turn it up until big bubbles cover the surface. Then turn it down and wait: the pot takes a moment to settle into small ones.</p>
</section>

<style>
	.lid {
		display: flex;
		align-items: center;
		justify-content: space-between;
		min-height: var(--tap);
		font-size: 14px;
		font-weight: 600;
	}
	section p {
		margin-top: 4px;
	}
</style>
