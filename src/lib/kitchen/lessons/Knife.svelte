<script lang="ts">
	/** A chef's knife. `along` runs from the tip to the handle, `up` from the edge to the spine. */
	import { path, type Vec2 } from '#lib/lessons/geometry.js';

	let { place }: { place: (along: number, up: number, side: number) => Vec2 } = $props();
	const uid = $props.id();

	const blade: readonly Vec2[] = [[0, 1], [14, 0.2], [44, 0], [112, 0], [116, 3], [116, 31], [70, 30], [34, 22], [10, 9]];
	const bevel: readonly Vec2[] = [[0, 1], [14, 0.2], [44, 0], [112, 0], [113, 5], [44, 5], [16, 5]];
	const handle: readonly Vec2[] = [[116, 10], [124, 9], [150, 6], [176, 6], [184, 11], [183, 23], [174, 27], [150, 25], [130, 29], [116, 31]];
	const drawn = $derived((points: readonly Vec2[], side = 0) => path(points.map(([along, up]) => place(along, up, side))));
</script>

<g>
	<linearGradient id="{uid}steel" x1="0" y1="0" x2=".3" y2="1">
		<stop offset="0" stop-color="#b3b9c4" /><stop offset=".5" stop-color="#e3e7ee" /><stop offset="1" stop-color="#c3c9d3" />
	</linearGradient>
	<path d={drawn(blade, 1.6)} fill="#7e848f" />
	<path d={drawn(blade)} fill="url(#{uid}steel)" />
	<path d={drawn(bevel)} fill="#f4f7fb" opacity=".85" />
	<path d={drawn(handle, 5)} fill="#15161a" />
	<path d={drawn(handle)} fill="#2c2e35" />
	{#each [132, 150, 168] as x (x)}
		{@const c = place(x, 17, 0)}
		<circle cx={c[0]} cy={c[1]} r="2.6" fill="#b9bec8" />
	{/each}
</g>
