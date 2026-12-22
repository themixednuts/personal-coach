<script lang="ts">
	import { Clip } from './clip.svelte.js';
	import CueRail from './CueRail.svelte';
	import type { ClipCue } from './cues.js';
	import DemoClip from './DemoClip.svelte';

	/** A clip with its cues stacked under it (a workout's guide): cue chips and the current cue. */
	let {
		name,
		url,
		posterUrl,
		cues
	}: { name: string; url: string; posterUrl: string; cues?: readonly ClipCue[] } = $props();
	const clip = new Clip(
		() => url,
		() => cues
	);
</script>

<div class="guide-clip">
	<DemoClip {clip} {name} poster={posterUrl} player={!clip.cues.length} />
	<CueRail {clip} {name} layout="chips" />
</div>
