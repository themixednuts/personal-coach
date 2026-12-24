<script lang="ts">
	/**
	 * The middle of the body cut across and seen from above, with a hand pressing into each side:
	 * what bracing does all the way round.
	 */
	import { blend, hull, lerp, path, ramp, type Vec2 } from '#lib/lessons/geometry.js';
	import type { Belly } from './model.js';

	let { way, t, label }: { way: Belly; t: number; label: string } = $props();
	const uid = $props.id();

	const firm = $derived(way === 'brace' ? ramp(t, 0.1, 0.95) : 0);
	const sucked = $derived(way === 'suck' ? ramp(t, 0.1, 0.95) : 0);
	const middle = [180, 128] as const;
	/** The outline `inside` pixels in from the skin; 0 is the front and it runs clockwise. */
	const edge = $derived((turn: number, inside: number): Vec2 => {
		const [s, c] = [Math.sin(turn), Math.cos(turn)];
		const front = Math.max(0, c) ** 2;
		const side = s * s;
		const rx = 98 + side * (firm * 9 - sucked * 9) - inside;
		const ry = 68 + front * (firm * 7 - sucked * 21) - inside;
		// Flatter than an ellipse in front and in back, with a dip over the spine.
		const flat = 1 / (Math.abs(s) ** 2.5 + Math.abs(c) ** 2.5) ** (1 / 2.5);
		const dip = c < 0 ? 7 * Math.max(0, 1 - Math.abs(s) * 4.4) : 0;
		return [middle[0] + s * rx * flat, middle[1] - c * (ry - dip) * flat];
	});
	const around = (from: number, to: number, inside: number, n = 26) => Array.from({ length: n + 1 }, (_, i) => edge(lerp(from, to, i / n), inside));
	const band = (from: number, to: number, outer: number, inner: number) => path([...around(from, to, outer), ...around(from, to, inner).reverse()]);

	const thick = $derived(15 + firm * 8 - sucked * 2);
	/** Front, sides and back, as parts of a turn. */
	const muscles = [
		[0.03, 0.5],
		[-0.5, -0.03],
		[0.6, 2.32],
		[-2.32, -0.6]
	] as const;
	const muscle = $derived(blend(['#eab9ab', '#d9705f', '#bf2f26'], firm));
	const backMuscle = $derived(blend(['#eab9ab', '#d9705f', '#bf2f26'], ramp(firm, 0.3, 1)));
	const ring = ([x, y]: Vec2, r: number): Vec2[] => Array.from({ length: 18 }, (_, i) => [x + Math.cos((i / 9) * Math.PI) * r, y + Math.sin((i / 9) * Math.PI) * r]);
	const finger = (a: Vec2, ra: number, b: Vec2, rb: number) => path(hull([...ring(a, ra), ...ring(b, rb)]));
	/** Fingertips press in while it is soft, and are pushed out once it is firm. */
	const press = $derived(lerp(9, -1, firm) - sucked * 1);
	const push = $derived(ramp(firm, 0.35, 0.8));
</script>

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<clipPath id="{uid}in"><path d={path(around(0, Math.PI * 2, 6 + thick))} /></clipPath>
	</defs>
	<path d={path(around(0, Math.PI * 2, 0, 90))} fill="#d79a72" />
	<path d={path(around(0, Math.PI * 2, 5, 90))} fill="#f6d9b8" />
	<path d={path(around(0, Math.PI * 2, 6 + thick, 90))} fill="#fdf3ea" />
	{#each muscles as [from, to], i (i)}<path d={band(from, to, 7, 6 + thick)} fill={muscle} class="muscle" />{/each}
	<!-- The two long muscles beside the spine, and the spine -->
	{#each [-1, 1] as side (side)}
		<ellipse cx={middle[0] + side * 29} cy={middle[1] + 41 + firm} rx={20 + firm * 2} ry={13.5 + firm * 2.5} fill={backMuscle} class="muscle" />
	{/each}
	<path d="M{middle[0] - 5} {middle[1] + 38}h10l3 20q-8 5-16 0z" fill="#f3ead9" stroke="#cdbb98" stroke-width="1.6" />
	<ellipse cx={middle[0]} cy={middle[1] + 24} rx="19" ry="14" fill="#f9f2e4" stroke="#cdbb98" stroke-width="1.8" />

	{#each [-1, 1] as const as side (side)}
		{@const tip = edge((side * Math.PI) / 2, press)}
		<g>
			<path d={finger([tip[0] + side * 7, tip[1] + 11], 6.6, [tip[0] + side * 52, tip[1] + 17], 9)} fill="#b87a55" />
			<path d={finger([tip[0] + side * 7.5, tip[1]], 7.4, [tip[0] + side * 40, tip[1] - 1], 9)} fill="#d79a72" />
			<path d={finger([tip[0] + side * 40, tip[1] - 1], 9, [tip[0] + side * 120, tip[1] + 6], 21)} fill="#d79a72" />
			<path d={finger([tip[0] + side * 5, tip[1] - 1], 3.2, [tip[0] + side * 9, tip[1] - 1], 3.2)} fill="#f4d3bc" />
		</g>
		{#if push > 0}
			<path d="M{middle[0] + side * (64 - 6 * (1 - push))} {middle[1] - 9}l{side * 9} 9l{-side * 9} 9" class="push" opacity={push} />
		{/if}
	{/each}
	{#if push > 0}<path d="M{middle[0] - 9} {middle[1] - 34 + 6 * (1 - push)}l9 -9l9 9" class="push" opacity={push} />{/if}
	<text x={middle[0]} y="24" class="tag">Front</text><text x={middle[0]} y="226" class="tag">Back</text>
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.muscle {
		stroke: #fff;
		stroke-width: 1.6;
	}
	.push {
		fill: none;
		stroke: #bf2f26;
		stroke-width: 4;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.tag {
		fill: var(--ink-2);
		font-size: 14px;
		font-weight: 600;
		text-anchor: middle;
	}
</style>
