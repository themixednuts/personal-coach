<script lang="ts">
	import Block from './Block.svelte';
	import Claw from './Claw.svelte';
	import Flat from './Flat.svelte';
	import { cubeSizes, readClaw, readCut, readFlat, type CubeSize } from './model.js';
	import Scene from '#lib/lessons/Scene.svelte';
	import Scrub from '#lib/lessons/Scrub.svelte';

	let { level }: { level: 2 | 3 } = $props();

	let flat = $state(0);
	const flats = [0, 0.45, 0.76, 1];

	let curl = $state(0);
	const curls = [0, 0.6, 1];

	const names: Record<CubeSize, string> = { eighth: '⅛ inch', quarter: '¼ inch', threeQuarter: '¾ inch' };
	let size = $state<CubeSize>('quarter');
	let at = $state(0);
	const cuts = [0, 0.17, 0.4, 0.62, 1];
	const words = [
		{ word: 'Slice', means: 'flat pieces, all as thick as each other' },
		{ word: 'Julienne', means: 'thin sticks, about ⅛ inch wide' },
		{ word: 'Dice', means: 'small cubes, about ¼ to ½ inch' },
		{ word: 'Mince', means: 'tiny pieces, smaller than a dice' },
		{ word: 'Chop', means: 'pieces. The shape doesn’t matter' }
	];
</script>

<Scene
	title="Give it a flat side"
	{level}
	tint="green"
	now={flat}
	reading={readFlat(flat)}
	frames={flats.map((a) => ({ show: a, reading: readFlat(a) }))}
>
	{#snippet picture(now, label)}<Flat at={now} {label} />{/snippet}
	{#snippet controls()}
		<Scrub bind:value={flat} label="Steady the potato" from="Round" to="Flat" says={readFlat(flat).title} stops={flats} seconds={9} />
	{/snippet}
</Scene>

<Scene
	title="Hold it like a claw"
	{level}
	tint="green"
	now={curl}
	reading={readClaw(curl)}
	frames={curls.map((c) => ({ show: c, reading: readClaw(c) }))}
>
	{#snippet picture(now, label)}<Claw curl={now} {label} />{/snippet}
	{#snippet controls()}
		<Scrub bind:value={curl} label="Curl your fingers" from="Flat" to="Curled" says={readClaw(curl).title} stops={curls} />
	{/snippet}
</Scene>

<Scene
	title="Slices, then sticks, then cubes"
	{level}
	tint="green"
	now={{ size, at }}
	reading={readCut(size, at)}
	frames={[
		{ show: { size: 'quarter' as CubeSize, at: 0.29 }, reading: readCut('quarter', 0.29) },
		{ show: { size: 'quarter' as CubeSize, at: 0.47 }, reading: readCut('quarter', 0.47) },
		{ show: { size: 'eighth' as CubeSize, at: 0.72 }, reading: readCut('eighth', 0.72) },
		...cubeSizes.map((s) => ({ show: { size: s, at: 1 }, reading: readCut(s, 1) }))
	]}
>
	{#snippet picture(now, label)}<Block size={now.size} at={now.at} {label} />{/snippet}
	{#snippet controls()}
		<div class="pc-seg" role="group" aria-label="How wide you cut">
			{#each cubeSizes as s (s)}<button type="button" aria-pressed={size === s} onclick={() => (size = s)}>{names[s]}</button>{/each}
		</div>
		<Scrub bind:value={at} label="Move the knife" from="Whole" to="Cubes" says={readCut(size, at).title} stops={cuts} seconds={14} />
	{/snippet}
</Scene>

<section class="pc-card">
	<svelte:element this={`h${level}`} class="pc-headline">What the recipe’s word means</svelte:element>
	<dl>
		{#each words as w (w.word)}<div><dt>{w.word}</dt><dd>{w.means}</dd></div>{/each}
	</dl>
	<p class="pc-callout">Whichever it is, keep the pieces one size. They cook at the same rate, so none are raw when the rest are done.</p>
</section>

<style>
	dl {
		margin: var(--space-2) 0 var(--space-3);
	}
	dl div {
		display: grid;
		grid-template-columns: 5.5rem minmax(0, 1fr);
		gap: var(--space-3);
		padding: 8px 0;
		border-top: 1px solid var(--hairline);
		font-size: 14px;
		line-height: 20px;
	}
	dt {
		font-weight: 600;
	}
	dd {
		margin: 0;
	}
</style>
