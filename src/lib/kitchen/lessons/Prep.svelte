<script lang="ts">
	/**
	 * What comes before dicing: find the root, take the stem end off, stand the onion on that flat
	 * end, halve it through the root, peel, and lay it flat side down. One onion, turned in space:
	 * its own axes are u (root to stem), v, and w (across the cut that halves it).
	 */
	import { box, camera, clamp, hull, lerp, noise, path, ramp, turnBetween, type Axes, type Vec2, type Vec3 } from '#lib/lessons/geometry.js';
	import Knife from './Knife.svelte';

	let { at, label }: { at: number; label: string } = $props();
	const uid = $props.id();

	const tilt = 36;
	const turn = 32;
	const view = camera({ tilt, turn, scale: 1.16, at: [172, 152] });
	/** Towards the viewer. */
	const [sinT, cosT, sinR, cosR] = [Math.sin((tilt * Math.PI) / 180), Math.cos((tilt * Math.PI) / 180), Math.sin((turn * Math.PI) / 180), Math.cos((turn * Math.PI) / 180)];
	const eye: Vec3 = [sinR * cosT, -cosR * cosT, sinT];
	const dot = (a: Vec3, b: Vec3) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

	const [U, V, W] = [62, 53, 46];
	const stem = 50;
	const steps = (from: number, to: number, n: number) => Array.from({ length: n + 1 }, (_, i) => lerp(from, to, i / n));
	const round = (u: number) => Math.sqrt(Math.max(0, 1 - (u / U) ** 2));

	// ---- How it stands: where u, v and w point ----
	const lying: Axes = [[1, 0, 0], [0, 1, 0], [0, 0, 1]];
	const standing: Axes = [[0, 0, -1], [1, 0, 0], [0, -1, 0]];
	/** The far half ends up flat side down too, turned the other way. */
	const lyingFar: Axes = [[1, 0, 0], [0, -1, 0], [0, 0, -1]];

	type Pose = { axes: Axes; at: Vec3 };
	const world = (pose: Pose, [u, v, w]: Vec3): Vec3 =>
		[0, 1, 2].map((i) => pose.at[i] + pose.axes[0][i] * u + pose.axes[1][i] * v + pose.axes[2][i] * w) as unknown as Vec3;
	const seen = (pose: Pose, p: Vec3) => view(world(pose, p));
	const mix = (a: Vec3, b: Vec3, t: number): Vec3 => [lerp(a[0], b[0], t), lerp(a[1], b[1], t), lerp(a[2], b[2], t)];

	const trimming = $derived(clamp((at - 0.14) / 0.2));
	const standUp = $derived(ramp(at, 0.36, 0.46));
	const halving = $derived(clamp((at - 0.47) / 0.17));
	const apart = $derived(ramp(at, 0.65, 0.77));
	const laid = $derived(ramp(at, 0.78, 0.84));
	const peeling = $derived(clamp((at - 0.84) / 0.12));
	const trimmed = $derived(trimming > 0.6);
	const halved = $derived(at > 0.47);

	const whole = $derived<Pose>({ axes: turnBetween(lying, standing, standUp), at: [lerp(-12, 0, standUp), 0, lerp(W, stem, standUp)] });
	const near = $derived<Pose>({ axes: turnBetween(standing, lying, apart), at: mix([0, 0, stem], [-34, -46, 0], apart) });
	const far = $derived<Pose>({ axes: turnBetween(standing, lyingFar, laid), at: mix(mix([0, 0, stem], [22, 58, stem], apart), [48, 54, 0], laid) });

	type Part = 'whole' | 'near' | 'far';
	const arc = (part: Part): [number, number] => (part === 'whole' ? [0, 2] : part === 'near' ? [0, 1] : [1, 2]);
	/** A point on the skin: `k` half-turns around the axis. */
	const skin = (u: number, k: number, grow = 1): Vec3 => [u, V * round(u) * grow * Math.cos(k * Math.PI), W * round(u) * grow * Math.sin(k * Math.PI)];

	/** The outline of the part between two places along the axis. */
	function outline(pose: Pose, part: Part, from: number, to: number, tip = false) {
		const [a, b] = arc(part);
		const points = steps(from, to, 18).flatMap((u) => steps(a, b, 18).map((k) => seen(pose, skin(u, k))));
		if (tip) points.push(...steps(0, 2, 8).map((k) => seen(pose, [73, 7 * Math.cos(k * Math.PI), 7 * Math.sin(k * Math.PI)])));
		return path(hull(points));
	}
	/** Lines from root to stem, where they face the viewer. */
	function veins(pose: Pose, part: Part, from: number, to: number) {
		const [a, b] = arc(part);
		return steps(a, b, part === 'whole' ? 20 : 10).slice(0, -1).flatMap((k) => {
			const line = steps(from, to, 26)
				.map((u) => skin(u, k + 0.03))
				.filter(([u, v, w]) => {
					const out = world({ axes: pose.axes, at: [0, 0, 0] }, [u / U ** 2, v / V ** 2, w / W ** 2]);
					return dot(out, eye) > 0.0015;
				});
			return line.length > 3 ? [path(line.map((p) => seen(pose, p)), false)] : [];
		});
	}
	/** The end where the stem was, with its rings. */
	function stemFace(pose: Pose, part: Part) {
		if (dot(pose.axes[0], eye) <= 0.02) return null;
		const [a, b] = arc(part);
		const ring = (s: number) => steps(a, b, 26).map((k) => seen(pose, skin(stem, k, s)));
		return { face: path(ring(1)), rings: [0.8, 0.6, 0.4, 0.2].map((s) => path(ring(s), part === 'whole')) };
	}
	/** The side the knife opened: layers that all meet at the root. */
	function cutFace(pose: Pose, side: 1 | -1) {
		const normal = pose.axes[2].map((n) => n * side) as unknown as Vec3;
		if (dot(normal, eye) <= 0.02) return null;
		const edge = (s: number, from = -U) => [...steps(from, stem, 26).map((u) => [u, V * round(u) * s, 0] as Vec3), ...steps(stem, from, 26).map((u) => [u, -V * round(u) * s, 0] as Vec3)];
		return {
			face: path(edge(1).map((p) => seen(pose, p))),
			rings: [0.86, 0.71, 0.56, 0.41, 0.27, 0.13].map((s) => path([...edge(s, -50)].map((p) => seen(pose, p)), false)),
			root: path(steps(0, 2, 16).map((k) => seen(pose, [-52 + 7 * Math.cos(k * Math.PI), 13 * Math.sin(k * Math.PI), 0])))
		};
	}
	const beard = (pose: Pose, part: Part) =>
		Array.from({ length: 13 }, (_, i) => {
			const k = noise(i * 3) * 2;
			const [v, w] = [Math.cos(k * Math.PI), Math.sin(k * Math.PI)];
			if ((part === 'near' && w < 0) || (part === 'far' && w > 0)) return '';
			const r = 3 + noise(i * 5) * 7;
			const wild = 1.6 + noise(i) * 0.8;
			const hair: Vec3[] = [[-U + 1.5, v * r, w * r], [-U - 7, v * r * 1.3, w * r * 1.3], [-U - 13 - noise(i * 7) * 6, v * r * wild, w * r * wild]];
			return path(hair.map((p) => seen(pose, p)), false);
		});

	// ---- The skin comes off from the stem end back to the root ----
	const border = $derived(lerp(stem, -U + 6, peeling));
	function cuff(pose: Pose, part: Part) {
		const [a, b] = arc(part);
		const inner = steps(a, b, 22).map((k) => seen(pose, skin(border, k)));
		const lifted = steps(b, a, 22).map((k) => {
			const [, v, w] = skin(Math.max(border, -44), k, 1.12);
			return seen(pose, [border - 11, v, w]);
		});
		return path([...inner, ...lifted]);
	}

	// ---- Knives ----
	const trimZ = $derived(lerp(112, 0, ramp(trimming, 0.1, 0.62)) + ramp(trimming, 0.78, 1) * 130);
	const halveZ = $derived(lerp(stem + U + 22, 0, ramp(halving, 0.08, 1)));
	const trimKnife = $derived((along: number, up: number, side: number): Vec2 => view([stem - 12 + side, V + 20 - along, trimZ + up]));
	const halveKnife = $derived((along: number, up: number, side: number): Vec2 => view([-58 + along, side, halveZ + up]));

	const board = box(view, [-150, -122, -10], [312, 240, 10]);
	const tag = (p: Vec3) => seen(whole, p);
	const shade = $derived(
		halved
			? [
					{ c: view([far.at[0], far.at[1], 0]), r: apart },
					{ c: view([near.at[0], near.at[1], 0]), r: 1 }
				]
			: [{ c: view([whole.at[0], 0, 0]), r: 1 }]
	);
</script>

{#snippet half(pose: Pose, part: Part)}
	{@const cut = part === 'whole' ? null : cutFace(pose, part === 'near' ? -1 : 1)}
	{@const end = trimmed || halved ? stemFace(pose, part) : null}
	{#each beard(pose, part) as d, i (i)}{#if d}<path {d} class="root" />{/if}{/each}
	{#if peeling > 0}
		<path d={outline(pose, part, -U, stem)} fill="url(#{uid}flesh)" />
		{#each veins(pose, part, border, stem) as d, i (i)}<path {d} class="vein" />{/each}
	{/if}
	{#if peeling < 1}
		<g opacity={1 - ramp(peeling, 0.72, 1)}>
			<path d={outline(pose, part, -U, peeling > 0 ? border : trimmed || halved ? stem : U, !(trimmed || halved))} fill="url(#{uid}skin)" />
			{#each veins(pose, part, -U + 2, peeling > 0 ? border : trimmed || halved ? stem : U - 1) as d, i (i)}<path {d} class="vein dry" />{/each}
			{#if peeling > 0.01}<path d={cuff(pose, part)} class="cuff" />{/if}
		</g>
	{/if}
	{#if end}
		<path d={end.face} class="cut" />
		{#each end.rings as d, i (i)}<path {d} class="ring" />{/each}
	{/if}
	{#if cut}
		<path d={cut.face} class="cut" stroke-width={peeling > 0.5 ? 0.8 : 2.4} style:stroke={peeling > 0.5 ? undefined : '#a5662c'} />
		{#each cut.rings as d, i (i)}<path {d} class="ring" />{/each}
		<path d={cut.root} class="core" />
	{/if}
{/snippet}

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<radialGradient id="{uid}skin" cx=".36" cy=".26" r=".86">
			<stop offset="0" stop-color="#f3c78a" /><stop offset=".4" stop-color="#d9964f" /><stop offset=".8" stop-color="#ad6529" /><stop offset="1" stop-color="#874a1b" />
		</radialGradient>
		<radialGradient id="{uid}flesh" cx=".36" cy=".26" r=".9">
			<stop offset="0" stop-color="#fffdf3" /><stop offset=".45" stop-color="#f3efd0" /><stop offset=".85" stop-color="#d5d19a" /><stop offset="1" stop-color="#b9b57c" />
		</radialGradient>
		<linearGradient id="{uid}wood" x1="0" x2="1" y2=".5"><stop offset="0" stop-color="#e3b98a" /><stop offset="1" stop-color="#cf9d68" /></linearGradient>
		<clipPath id="{uid}board"><path d={board.top} /></clipPath>
		<filter id="{uid}soft" x="-30%" y="-30%" width="160%" height="160%"><feGaussianBlur stdDeviation="4" /></filter>
	</defs>

	<path d={board.left} fill="#a87443" /><path d={board.right} fill="#8f5f34" /><path d={board.top} fill="url(#{uid}wood)" />
	<g clip-path="url(#{uid}board)" class="grain">
		{#each [-104, -80, -52, -30, -4, 22, 44, 70, 96] as y, i (y)}
			<path d={path(steps(-150, 162, 12).map((x) => view([x, y + Math.sin(x / 40 + i) * 4, 0])), false)} />
		{/each}
	</g>
	{#each shade as s, i (i)}<ellipse cx={s.c[0] - 6} cy={s.c[1] + 4} rx="70" ry="40" fill="#5b3512" opacity={0.3 * s.r} filter="url(#{uid}soft)" />{/each}

	{#if !halved}
		{#if trimming > 0 && trimming <= 0.62}
			<!-- The knife stands between the onion and the end it takes off -->
			{@render half(whole, 'whole')}
			<Knife place={trimKnife} />
			{#if trimming > 0.12}<path d={outline(whole, 'whole', stem, U, true)} fill="url(#{uid}skin)" />{/if}
		{:else}
			{@render half(whole, 'whole')}
			{#if trimming > 0.62 && standUp < 1}
				{@const off = ramp(trimming, 0.62, 1)}
				<g opacity={1 - standUp}>
					{#if trimming < 1}<Knife place={trimKnife} />{/if}
					<path d={outline({ axes: lying, at: [-12 + 26 * off, -10 * off, lerp(W, 27, off)] }, 'whole', stem, U, true)} fill="url(#{uid}skin)" />
				</g>
			{/if}
		{/if}
		{#if trimming === 0}
			{@const [r, s] = [tag([-U - 16, 0, 0]), tag([74, 0, 0])]}
			<g class="tag" opacity={1 - ramp(at, 0.1, 0.14)}>
				<path d="M{r[0]} {r[1] - 14}V{r[1] - 40}M{s[0]} {s[1] - 10}V{s[1] - 46}" />
				<text x={r[0]} y={r[1] - 47}>Root</text><text x={s[0]} y={s[1] - 53}>Stem</text>
			</g>
		{/if}
	{:else}
		{@render half(far, 'far')}
		{#if halving < 1 || apart < 0.3}<g opacity={1 - ramp(apart, 0, 0.3)}><Knife place={halveKnife} /></g>{/if}
		{@render half(near, 'near')}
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
	.vein {
		fill: none;
		stroke: #a9ab66;
		stroke-width: 1;
		opacity: 0.55;
	}
	.vein.dry {
		stroke: #7d4417;
		opacity: 0.5;
	}
	.root {
		fill: none;
		stroke: #8a6335;
		stroke-width: 1.7;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.cut {
		fill: #fffef6;
		stroke: #cfc890;
	}
	.ring {
		fill: none;
		stroke: #c9c98d;
		stroke-width: 1.5;
	}
	.core {
		fill: #e6d5a4;
		stroke: #b99f63;
		stroke-width: 1;
	}
	.cuff {
		fill: #e2a866;
		stroke: #8f5220;
		stroke-width: 1.2;
		stroke-linejoin: round;
	}
	.tag path {
		stroke: var(--ink);
		stroke-width: 1.6;
	}
	.tag text {
		fill: var(--ink);
		font-size: 14px;
		font-weight: 700;
		text-anchor: middle;
	}
</style>
