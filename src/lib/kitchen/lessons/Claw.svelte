<script lang="ts">
	/**
	 * The hand that holds the food, seen from the thumb's side with the knife edge-on. `curl`
	 * folds the fingers from flat (a tip under the blade) to a claw (a knuckle against it).
	 */
	import { hull, lerp, path, ramp, type Vec2 } from '#lib/lessons/geometry.js';

	let { curl, label }: { curl: number; label: string } = $props();
	const uid = $props.id();

	const bladeX = 214;
	const board = 214;
	type Joint = readonly [x: number, y: number, r: number];

	const bent = $derived(ramp(curl, 0, 1));
	/** Knuckle, middle joint, last joint, tip. */
	const finger = $derived((dx: number, dy: number, size: number): Joint[] => {
		const joints: Joint[] = [[lerp(116, 149, bent) + dx, lerp(82, 74, bent) + dy, 19 * size]];
		const bones = [
			[50, lerp(8, 10, bent), 16.5],
			[36, lerp(13, 116, bent), 14.5],
			[29, lerp(20, 128, bent), 12.5]
		];
		for (const [length, degrees, r] of bones) {
			const [x, y] = joints[joints.length - 1];
			const angle = (degrees * Math.PI) / 180;
			joints.push([x + Math.cos(angle) * length * size, y + Math.sin(angle) * length * size, r * size]);
		}
		return joints;
	});
	const front = $derived(finger(0, 0, 1));
	const middle = $derived(finger(-7, -9, 1.02));
	const ring = $derived(finger(-20, -14, 0.96));
	const thumb = $derived<Joint[]>([
		[lerp(48, 62, bent), lerp(108, 106, bent), 21],
		[lerp(92, 98, bent), lerp(128, 127, bent), 15],
		[lerp(130, 128, bent), lerp(134, 134, bent), 12]
	]);
	const palm = $derived<Joint[]>([[-30, lerp(92, 78, bent), 34], [lerp(40, 56, bent), lerp(90, 78, bent), 33], front[0]]);

	/** The outline around two joints is the hull of their circles. */
	const circle = ([x, y, r]: Joint): Vec2[] =>
		Array.from({ length: 28 }, (_, i) => [x + Math.cos((i / 14) * Math.PI) * r, y + Math.sin((i / 14) * Math.PI) * r]);
	const limb = (joints: readonly Joint[]) => joints.slice(1).map((joint, i) => path(hull([...circle(joints[i]), ...circle(joint)]))).join('');

	const tip = $derived(front[3]);
	const inPath = $derived(tip[0] + tip[2] > bladeX - 2);
	/** The blade comes down only as far as the finger lets it. */
	const edge = $derived(inPath ? 86 : lerp(112, board - 1, ramp(curl, 0.6, 0.95)));
	const nail = $derived.by(() => {
		const [a, b] = [front[2], front[3]];
		const angle = Math.atan2(b[1] - a[1], b[0] - a[0]);
		return { x: b[0] + Math.sin(angle) * 8.5 + Math.cos(angle) * 1, y: b[1] - Math.cos(angle) * 8.5 + Math.sin(angle) * 1, turn: (angle * 180) / Math.PI };
	});
	/** Light along the back of the finger. */
	const shine = $derived(
		path(
			front.slice(0, 3).map(([x, y, r], i) => {
				const next = front[i + 1];
				const angle = Math.atan2(next[1] - y, next[0] - x);
				return [x + Math.sin(angle) * r * 0.55, y - Math.cos(angle) * r * 0.55] as Vec2;
			}),
			false
		)
	);
	const layers = [0.82, 0.64, 0.46, 0.28];
	const arc = (s: number) => `M${212 - 112 * s} ${board}A${112 * s} ${92 * s} 0 0 1 ${212 + 112 * s} ${board}`;
</script>

{#snippet part(joints: string, tone: string)}
	<path d={joints} class="line" />
	<path d={joints} class={tone} />
{/snippet}

<svg viewBox="0 0 360 250" role="img" aria-label={label}>
	<defs>
		<linearGradient id="{uid}steel" x1="0" x2="1">
			<stop offset="0" stop-color="#9aa1ad" /><stop offset=".45" stop-color="#f4f6f9" /><stop offset="1" stop-color="#a7adb9" />
		</linearGradient>
		<radialGradient id="{uid}flesh" cx=".35" cy=".3" r=".9">
			<stop offset="0" stop-color="#fffdf3" /><stop offset=".6" stop-color="#f3efd0" /><stop offset="1" stop-color="#d9d5a2" />
		</radialGradient>
		<clipPath id="{uid}danger"><rect x={bladeX - 6} y="0" width="160" height="250" /></clipPath>
	</defs>

	<rect x="-10" y={board} width="380" height="60" fill="#d8a873" />
	<rect x="-10" y={board} width="380" height="5" fill="#eac59a" />

	<!-- Half an onion, cut side down, with its layers -->
	<path d="{arc(1)}Z" fill="url(#{uid}flesh)" stroke="#b5b277" stroke-width="1.5" />
	{#each layers as s (s)}<path d={arc(s)} class="layer" />{/each}
	{#if edge > 124}<path d="M{bladeX} 122V{Math.min(edge, board)}" stroke="#6d6a35" stroke-width="4" />{/if}

	{@render part(limb(ring), 'skin far')}
	{@render part(limb(middle), 'skin mid')}
	{@render part(limb(palm) + limb(front), 'skin')}
	<path d={shine} class="shine" />
	{@render part(limb(thumb), 'skin')}
	<path d={limb([[lerp(20, 34, bent), 92, 22], thumb[0]])} class="skin" />
	<rect x={nail.x - 7} y={nail.y - 3.6} width="14.5" height="7.2" rx="3.4" class="nail" transform="rotate({nail.turn} {nail.x} {nail.y})" />
	{#each [front[1], front[2]] as [x, y, r], i (i)}
		<path d="M{x - 5} {y - r * 0.5}q5 -4 10 1" class="crease" />
	{/each}
	{#if inPath}<g clip-path="url(#{uid}danger)"><path d={limb(front)} class="danger" /></g>{/if}

	<!-- The knife, edge-on -->
	<path d="M{bladeX - 1} {edge}L{bladeX - 7} {edge - 30}V-10H{bladeX + 8}V{edge - 30}L{bladeX + 2} {edge}Z" fill="url(#{uid}steel)" stroke="#6f7682" stroke-width="1.5" stroke-linejoin="round" />
	<text x={bladeX + 18} y="28" class="name">Knife</text>
	{#if inPath}<path d="M{bladeX} {edge + 4}V{board}" class="course" />{/if}
</svg>

<style>
	svg {
		width: 100%;
		height: auto;
		overflow: hidden;
	}
	.layer {
		fill: none;
		stroke: #c9c98d;
		stroke-width: 2;
	}
	.line {
		fill: #74452a;
		stroke: #74452a;
		stroke-width: 4;
		stroke-linejoin: round;
	}
	.skin {
		fill: #cf976f;
	}
	.skin.mid {
		fill: #bd845d;
	}
	.skin.far {
		fill: #aa734e;
	}
	.shine {
		fill: none;
		stroke: #f0c4a2;
		stroke-width: 5;
		stroke-linecap: round;
		stroke-linejoin: round;
		opacity: 0.6;
	}
	.nail {
		fill: #f6dcc8;
		stroke: #9c6a48;
		stroke-width: 1;
	}
	.crease {
		fill: none;
		stroke: #74452a;
		stroke-width: 1.8;
		stroke-linecap: round;
		opacity: 0.55;
	}
	.danger {
		fill: #e5482d;
		opacity: 0.85;
	}
	.course {
		stroke: #e5482d;
		stroke-width: 3;
		stroke-dasharray: 5 6;
	}
	.name {
		fill: var(--ink-2);
		font-size: 14px;
		font-weight: 600;
	}
</style>
