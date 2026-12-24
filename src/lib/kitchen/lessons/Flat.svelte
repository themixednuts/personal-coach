<script lang="ts">
	/** A potato gets a flat side: one slice comes off, and it rolls onto the cut. */
	import { box, camera, clamp, hull, lerp, noise, path, ramp, turnBetween, type Axes, type Vec2, type Vec3 } from '#lib/lessons/geometry.js';
	import Knife from './Knife.svelte';
	import { flatStages } from './model.js';

	let { at, label }: { at: number; label: string } = $props();
	const uid = $props.id();

	const view = camera({ tilt: 36, turn: 30, scale: 1.12, at: [176, 160] });
	const [U, V, W] = [84, 50, 44];
	/** How far from the middle the knife goes through. */
	const cut = 32;
	const steps = (from: number, to: number, n: number) => Array.from({ length: n + 1 }, (_, i) => lerp(from, to, i / n));

	const slicing = $derived(clamp((at - flatStages.cut) / (flatStages.roll - flatStages.cut)));
	const rolling = $derived(ramp(at, flatStages.roll, flatStages.done));
	const through = $derived(ramp(slicing, 0.1, 0.66));
	const off = $derived(ramp(slicing, 0.66, 1));
	const isCut = $derived(through >= 1);
	/** Before it has a flat side, it rocks. */
	const rock = $derived(at < flatStages.cut ? Math.sin(at * 70) * 0.16 * (1 - at / flatStages.cut) + 0.08 : 0.08 * (1 - ramp(slicing, 0, 0.1)));

	const tilted = (angle: number): Axes => [[1, 0, 0], [0, Math.cos(angle), Math.sin(angle)], [0, -Math.sin(angle), Math.cos(angle)]];
	const down: Axes = [[1, 0, 0], [0, 0, 1], [0, -1, 0]];
	type Pose = { axes: Axes; at: Vec3 };
	const potato = $derived<Pose>({ axes: turnBetween(tilted(rock), down, rolling), at: [0, lerp(0, -10, rolling), lerp(W, cut, rolling)] });
	const slice = $derived<Pose>({ axes: turnBetween(tilted(0), [[1, 0, 0], [0, 0, -1], [0, 1, 0]], off), at: [lerp(0, -8, off), lerp(0, -112, off), lerp(W, V, off) + Math.sin(off * Math.PI) * 10 - off * (V - (V - cut)) * 1] });
	const world = (pose: Pose, p: Vec3): Vec3 => [0, 1, 2].map((i) => pose.at[i] + pose.axes[0][i] * p[0] + pose.axes[1][i] * p[1] + pose.axes[2][i] * p[2]) as unknown as Vec3;
	const seen = (pose: Pose, p: Vec3) => view(world(pose, p));

	/** A little fatter at one end, as potatoes are. */
	const fat = (u: number) => Math.sqrt(Math.max(0, 1 - (u / U) ** 2)) * (1 + 0.1 * (u / U));
	const skin = (u: number, k: number): Vec3 => [u, V * fat(u) * Math.cos(k), W * fat(u) * Math.sin(k)];
	/** Where the cut runs: for each place along it, how high the flat side reaches. */
	const rim = (u: number) => W * Math.sqrt(Math.max(0, fat(u) ** 2 - (cut / V) ** 2));
	const ends = steps(-U, U, 60).filter((u) => rim(u) > 0);
	const flat = [...ends.map((u): Vec3 => [u, -cut, rim(u)]), ...[...ends].reverse().map((u): Vec3 => [u, -cut, -rim(u)])];

	function body(pose: Pose, keep: (v: number) => boolean) {
		const points = steps(-U, U, 24).flatMap((u) => steps(0, Math.PI * 2, 30).map((k) => skin(u, k)).filter(([, v]) => keep(v)));
		return path(hull([...points, ...(isCut ? flat : [])].map((p) => seen(pose, p))));
	}
	const all = () => true;
	const kept = (v: number) => v >= -cut;
	const gone = (v: number) => v <= -cut;
	/** Which way the flat side looks. */
	const facing = (pose: Pose, sign: number) => {
		const [a, b, c] = [flat[0], flat[Math.floor(flat.length / 3)], flat[Math.floor((flat.length * 2) / 3)]].map((p) => seen(pose, p));
		return ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])) * sign > 0;
	};
	const eyes = Array.from({ length: 11 }, (_, i) => ({ u: (noise(i * 3 + 2) - 0.5) * 120, k: noise(i * 7 + 1) * Math.PI * 2, r: 1.6 + noise(i) * 1.6 }));
	const spots = $derived(
		eyes.flatMap((e) => {
			const p = skin(e.u, e.k);
			const out = world({ axes: potato.axes, at: [0, 0, 0] }, [p[0] / U ** 2, p[1] / V ** 2, p[2] / W ** 2]);
			// Only those on the side we see, and on what is left of the skin.
			return out[0] * 0.4 - out[1] * 0.7 + out[2] * 0.59 > 0.006 && (!isCut || p[1] > -cut + 4) ? [{ at: seen(potato, p), r: e.r }] : [];
		})
	);

	const knife = $derived((along: number, up: number, side: number): Vec2 => view([along - 88, -cut + side, lerp(128, 0, through) + ramp(off, 0.1, 0.6) * 140 + up]));
	const board = box(view, [-150, -128, -10], [306, 236, 10]);
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<radialGradient id="{uid}skin" cx=".38" cy=".26" r=".88">
			<stop offset="0" stop-color="#ebcb95" /><stop offset=".45" stop-color="#cfa262" /><stop offset=".85" stop-color="#a5753b" /><stop offset="1" stop-color="#835a2a" />
		</radialGradient>
		<linearGradient id="{uid}wood" x1="0" x2="1" y2=".5"><stop offset="0" stop-color="#e3b98a" /><stop offset="1" stop-color="#cf9d68" /></linearGradient>
		<clipPath id="{uid}board"><path d={board.top} /></clipPath>
		<filter id="{uid}soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="4" /></filter>
	</defs>
	<path d={board.left} fill="#a87443" /><path d={board.right} fill="#8f5f34" /><path d={board.top} fill="url(#{uid}wood)" />
	<g clip-path="url(#{uid}board)" class="grain">
		{#each [-104, -80, -52, -30, -4, 22, 44, 70, 92] as y, i (y)}<path d={path(steps(-150, 156, 12).map((x) => view([x, y + Math.sin(x / 40 + i) * 4, 0])), false)} />{/each}
	</g>
	<ellipse cx={view([0, potato.at[1], 0])[0] - 6} cy={view([0, potato.at[1], 0])[1] + 3} rx="92" ry="44" fill="#5b3512" opacity=".3" filter="url(#{uid}soft)" />

	<path d={body(potato, isCut ? kept : all)} fill="url(#{uid}skin)" />
	{#each spots as s, i (i)}<ellipse cx={s.at[0]} cy={s.at[1]} rx={s.r * 1.5} ry={s.r} fill="#7b5325" opacity=".65" />{/each}
	{#if isCut && facing(potato, 1)}<path d={path(flat.map((p) => seen(potato, p)))} class="flesh" />{/if}
	{#if isCut}
		<path d={body(slice, gone)} fill="url(#{uid}skin)" />
		{#if facing(slice, -1)}<path d={path(flat.map((p) => seen(slice, p)))} class="flesh" />{/if}
	{/if}
	{#if slicing > 0 && off < 0.6}<Knife place={knife} />{/if}
	{#if slicing > 0 && !isCut}
		<!-- What the knife is behind -->
		<path d={path(hull(steps(-U, U, 24).flatMap((u) => steps(0, Math.PI * 2, 30).map((k) => skin(u, k)).filter(([, v]) => gone(v))).concat(flat).map((p) => seen(potato, p))))} fill="url(#{uid}skin)" />
	{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.grain path {
		fill: none;
		stroke: #a9743f;
		stroke-width: 1.4;
		opacity: 0.35;
	}
	.flesh {
		fill: #f8ebb6;
		stroke: #d3b76c;
		stroke-width: 1.4;
	}
</style>
