<script lang="ts">
	/** The hinge from the side: with a wall behind, a stick along the back, or a weight in hand. */
	import { clamp, lerp, path, type Vec2 } from '#lib/lessons/geometry.js';
	import { body, stick, touching, wallAt, type Pose } from './body.js';
	import Person from './Person.svelte';

	let {
		pose,
		wall = false,
		withStick = false,
		weight = false,
		air = 0,
		flow = 0,
		flush = 0,
		label
	}: {
		pose: Pose;
		wall?: boolean;
		withStick?: boolean;
		weight?: boolean;
		/** How full the lungs are, 0 to 1, when they are shown. */
		air?: number;
		/** Which way the breath goes: -1 in, 1 out, 0 held. */
		flow?: number;
		flush?: number;
		label: string;
	} = $props();
	const uid = $props.id();
	const b = $derived(body(pose));
	const s = $derived(stick(b));
	const hang = $derived<Vec2>([b.shoulder[0] + 1, b.shoulder[1] + 60]);
	/** On the thighs while there is nothing to hold. */
	const rest = $derived<Vec2>([lerp(b.shoulder[0] + 4, b.knee[0] + 8, clamp(pose.lean / 40)), Math.min(b.shoulder[1] + 60, b.knee[1] + 4)]);
	const hands = $derived(
		withStick
			? { near: { at: s.low, out: 1 as const }, far: { at: s.high, out: 1 as const } }
			: weight
				? { near: { at: hang, out: 1 as const }, far: { at: [hang[0] + 4, hang[1] - 1] as Vec2, out: 1 as const } }
				: { near: { at: rest, out: 1 as const }, far: { at: [rest[0] + 5, rest[1] - 1] as Vec2, out: 1 as const } }
	);
	const touches = $derived(touching(b));
	const wallX = $derived(wallAt(pose.at));
	const lungs = $derived(b.line[9]);
	const mouth = $derived(b.beside(b.top, 19, 14));
	const floor = 228;
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<filter id="{uid}soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="4" /></filter>
		<linearGradient id="{uid}wood" x1="0" x2="1"><stop offset="0" stop-color="#c98d4e" /><stop offset="1" stop-color="#a66c33" /></linearGradient>
	</defs>
	<rect x="0" y={floor} width="360" height={250 - floor} class="floor" />
	{#if wall}
		<rect x="0" y="0" width={wallX} height={floor} class="wall" /><rect x={wallX - 7} y="0" width="7" height={floor} class="edge" /><rect x="0" y={floor - 12} width={wallX} height="12" class="skirt" />
	{/if}
	<ellipse cx={pose.at[0] + 8} cy={floor + 5} rx="56" ry="5.5" fill="#000" opacity=".22" filter="url(#{uid}soft)" />

	{#if weight}
		<g transform="translate({hang[0] + 4} {hang[1] + 1})"><circle r="19" fill="#23262d" /><circle r="13.5" fill="none" stroke="#3d424d" stroke-width="2.4" /></g>
	{/if}
	{#if withStick}
		<!-- The far hand holds it behind the head. -->
		<path d={path([s.from, s.to], false)} stroke="#6d4520" stroke-width="7.4" stroke-linecap="round" /><path d={path([s.from, s.to], false)} stroke="url(#{uid}wood)" stroke-width="5.4" stroke-linecap="round" />
	{/if}
	<Person body={b} ankle={pose.at} {hands} {flush} />
	{#if weight}
		<g transform="translate({hang[0] + 1} {hang[1] + 3})">
			<circle r="19" fill="#2f333c" /><circle r="15.5" fill="none" stroke="#4b515e" stroke-width="2" /><circle r="6" fill="#9ba2ae" /><circle r="2.6" fill="#5d636f" />
		</g>
		{#if air || flow || flush}
			<g transform="translate({lungs.at[0]} {lungs.at[1]}) rotate({lungs.angle})">
				<ellipse rx={7.5 + air * 4.5} ry={12 + air * 8} fill="#fff" opacity=".9" /><ellipse rx={5 + air * 4.5} ry={9.5 + air * 8} fill={flush ? '#e06a55' : '#8ec5ff'} />
			</g>
		{/if}
		{#if flow}
			<g transform="translate({mouth[0]} {mouth[1]}) rotate({b.top.angle * 0.35})" class="air">
				{#each [-7, 1, 9] as y, i (y)}
					<path d={flow > 0 ? `M6 ${y}q9 -3 18 0t${i === 1 ? 20 : 13} 0` : `M${i === 1 ? 44 : 37} ${y}q-9 -3 -18 0t-13 0`} />
					<path d={flow > 0 ? `M${i === 1 ? 39 : 32} ${y - 4}l5 4-5 4` : `M${i === 1 ? 18 : 11} ${y - 4}l-5 4 5 4`} />
				{/each}
			</g>
		{/if}
	{/if}
	{#if withStick}
		{#each [['head', true], ['upper', true], ['seat', touches]] as const as [where, on] (where)}
			{@const p = s.touch[where]}
			{#if on}
				<circle cx={p[0]} cy={p[1]} r="8.5" fill="#15803d" stroke="#fff" stroke-width="2.4" /><path d="M{p[0] - 3.6} {p[1]}l2.6 2.8 4.8-5.4" class="tick" />
			{:else}
				<circle cx={p[0]} cy={p[1]} r="9.5" fill="#fff" stroke="#c2410c" stroke-width="3" /><path d="M{p[0]} {p[1] - 4.4}v4.8M{p[0]} {p[1] + 4}v.2" class="bang" />
			{/if}
		{/each}
	{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.floor {
		fill: color-mix(in srgb, var(--ink) 20%, var(--surface));
	}
	.wall {
		fill: color-mix(in srgb, var(--ink) 10%, var(--surface));
	}
	.edge {
		fill: color-mix(in srgb, var(--ink) 24%, var(--surface));
	}
	.skirt {
		fill: color-mix(in srgb, var(--ink) 32%, var(--surface));
	}
	.air path {
		fill: none;
		stroke: var(--energy);
		stroke-width: 2.8;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.tick {
		fill: none;
		stroke: #fff;
		stroke-width: 2.4;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.bang {
		stroke: #c2410c;
		stroke-width: 3;
		stroke-linecap: round;
	}
</style>
