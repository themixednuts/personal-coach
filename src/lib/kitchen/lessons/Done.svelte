<script lang="ts">
	import { degrees, looksDone, meats, readDegrees, readSpot, safe, type Meat } from './model.js';
	import Probe from './Probe.svelte';
	import SafeTemperatures from './SafeTemperatures.svelte';
	import Scene from '#lib/lessons/Scene.svelte';
	import Scrub from '#lib/lessons/Scrub.svelte';

	let { level }: { level: 2 | 3 } = $props();

	const cuts: Record<Meat, string> = { poultry: 'Chicken thigh', ground: 'Burger', whole: 'Roast' };
	let meat = $state<Meat>('poultry');
	let at = $state(0.12);
	const depths = [0.12, 0.55, 1];

	const kinds: Record<Meat, string> = { poultry: 'Chicken', ground: 'Burger', whole: 'Roast' };
	let kind = $state<Meat>('ground');
	let heat = $state(0.2);
	const slide = (f: number) => (f - 100) / 80;
	const stops = $derived([slide(116), slide(looksDone + 4), slide(safe[kind].f), 1].filter((s, i, all) => all.indexOf(s) === i).sort((a, b) => a - b));
	const f = $derived(degrees(heat));
	const reading = $derived(readDegrees(kind, f));
	const frame = (k: Meat, degrees: number) => ({ show: { kind: k, degrees }, reading: readDegrees(k, degrees) });
</script>

<Scene
	title="Find the right spot"
	{level}
	tint="warm"
	now={{ meat, at }}
	reading={readSpot(meat, at)}
	frames={[
		{ show: { meat: 'poultry' as Meat, at: 0.12 }, reading: readSpot('poultry', 0.12) },
		...meats.map((k) => ({ show: { meat: k, at: 0.55 }, reading: { ...readSpot(k, 0.55), word: cuts[k] } })),
		{ show: { meat: 'poultry' as Meat, at: 1 }, reading: readSpot('poultry', 1) }
	]}
>
	{#snippet picture(now, label)}<Probe meat={now.meat} at={now.at} {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="What you’re checking">
			{#each meats as k (k)}<button type="button" aria-pressed={meat === k} onclick={() => (meat = k)}>{cuts[k]}</button>{/each}
		</div>
		<Scrub bind:value={at} label="Push the tip in" from="Edge" to="Far in" says={readSpot(meat, at).title} stops={depths} />
	{/snippet}
</Scene>

<Scene
	title="Go by the number, not the color"
	{level}
	tint="warm"
	now={{ kind, degrees: f }}
	{reading}
	frames={[frame('ground', looksDone + 4), frame('ground', 160), frame('poultry', 150), frame('poultry', 165), frame('whole', 145)]}
>
	{#snippet picture(now, label)}<Probe meat={now.kind} at={0.55} degrees={now.degrees} {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="What you’re cooking">
			{#each meats as k (k)}<button type="button" aria-pressed={kind === k} onclick={() => (kind = k)}>{kinds[k]}</button>{/each}
		</div>
		<Scrub bind:value={heat} label="Keep cooking" from="100 °F" to="180 °F" says="{f} °F. {reading.word}" {stops} />
	{/snippet}
</Scene>

<section class="pc-card">
	<svelte:element this={`h${level}`} class="pc-headline">How hot the inside has to get</svelte:element>
	<p class="pc-callout">These are the U.S. government’s safe minimums. Fish is also done when it turns opaque and flakes with a fork.</p>
	<SafeTemperatures />
</section>

<style>
	section p {
		margin-top: 4px;
	}
</style>
