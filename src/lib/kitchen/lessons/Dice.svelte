<script lang="ts">
	import Claw from './Claw.svelte';
	import { readClaw, readDice, readEven, turnAt } from './model.js';
	import Onion from './Onion.svelte';
	import Pieces from './Pieces.svelte';
	import Scene from './Scene.svelte';
	import Scrub from './Scrub.svelte';

	let { level }: { level: 2 | 3 } = $props();

	let curl = $state(0);
	const curls = [0, 0.6, 1];

	let at = $state(0);
	const cuts = [0, 0.2, turnAt, 0.6, 1];
	const cutFrames = [0, 0.2, 0.68, 1];

	let time = $state(0);
	const times = [0, 0.45, 1];
</script>

<Scene
	title="Hold the onion like a claw"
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
	title="Make the cuts"
	{level}
	tint="green"
	now={at}
	reading={readDice(at)}
	frames={cutFrames.map((a) => ({ show: a, reading: readDice(a) }))}
>
	{#snippet picture(now, label)}<Onion at={now} {label} />{/snippet}
	{#snippet controls()}
		<Scrub bind:value={at} label="Move the knife" from="Whole half" to="Diced" says={readDice(at).title} stops={cuts} seconds={14} />
		<p class="pc-callout">For finer dice, some cooks also make a cut or two level with the board, toward the root, before slicing across.</p>
	{/snippet}
</Scene>

<Scene
	title="Why even pieces matter"
	{level}
	tint="green"
	now={time}
	reading={readEven(time)}
	frames={times.map((t) => ({ show: t, reading: readEven(t) }))}
>
	{#snippet picture(now, label)}<Pieces time={now} {label} />{/snippet}
	{#snippet controls()}
		<Scrub bind:value={time} label="Cook both pans" from="Just in" to="Browned" says={readEven(time).title} stops={times} seconds={6} />
	{/snippet}
</Scene>
