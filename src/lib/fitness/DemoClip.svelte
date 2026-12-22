<script lang="ts">
	import { ChevronsRight, Pause, Play } from '@lucide/svelte';
	import { prefersReducedMotion } from 'svelte/motion';
	import type { Clip } from './clip.svelte.js';
	import { stamp } from './cues.js';

	/**
	 * A silent 3D form clip with the v2 player (StCues): play on the clip, the time in a pill, and a
	 * scrubber with a tick per catalog cue under it. Without JavaScript the browser's own controls
	 * show instead.
	 */
	let {
		clip,
		name,
		poster,
		autoplay = true,
		player = true
	}: {
		clip: Clip;
		name: string;
		poster: string;
		/** Play while on screen (never under reduced motion, never after a manual pause or jump). */
		autoplay?: boolean;
		/** Show play and the scrubber (a workout uses cue chips instead). */
		player?: boolean;
	} = $props();

	$effect(() => {
		clip.hydrated = true;
		const element = clip.video;
		// Metadata can arrive before hydration; read the length now if so.
		if (element && element.readyState >= HTMLMediaElement.HAVE_METADATA) clip.durationMs = element.duration * 1000;
		if (!element || !autoplay || prefersReducedMotion.current) return;
		const observer = new IntersectionObserver(
			([entry]) => {
				if (entry.isIntersecting && !clip.held) element.play().catch(() => {});
				else if (!entry.isIntersecting) element.pause();
			},
			{ threshold: 0.6 }
		);
		observer.observe(element);
		return () => observer.disconnect();
	});
</script>

<div class="pc-media">
	<!-- svelte-ignore a11y_media_has_caption (silent form demonstration; the cues are the text alternative) -->
	<video
		bind:this={clip.video}
		controls={!clip.hydrated}
		muted
		loop
		playsinline
		preload="metadata"
		{poster}
		aria-label={`${name} 3D demonstration`}
		onplay={() => (clip.playing = true)}
		onpause={() => (clip.playing = false)}
		onerror={() => (clip.failed = true)}
		onloadedmetadata={() => (clip.durationMs = (clip.video?.duration ?? 0) * 1000)}
		ontimeupdate={() => clip.tick()}
	>
		<source src={clip.src} type="video/mp4" />
		<a href={clip.src}>Open video</a>
	</video>
	{#if clip.hydrated}
		{#if player}
			<button
				type="button"
				class="pc-media__play"
				onclick={() => clip.toggle()}
				aria-label={clip.stepping ? 'Next keyframe' : clip.playing ? 'Pause clip' : 'Play clip'}
			>
				{#if clip.stepping}<ChevronsRight size={20} aria-hidden="true" />{:else if clip.playing}<Pause
						size={18}
						fill="currentColor"
						aria-hidden="true"
					/>{:else}<Play size={18} fill="currentColor" aria-hidden="true" />{/if}
			</button>
		{/if}
		<span class="pc-media__time" aria-hidden="true"
			>{stamp(clip.timeMs)}{clip.durationMs ? ` / ${stamp(clip.durationMs)}` : ''}</span
		>
	{/if}
</div>
{#if clip.hydrated && player}
	<div class="pc-scrub">
		{#if clip.durationMs}
			{#each clip.cues as cue, i (cue.atMs)}
				<span
					class="pc-scrub__tick"
					class:is-on={i === clip.current}
					aria-hidden="true"
					style:left="calc(10px + (100% - 20px) * {Math.min(1, cue.atMs / clip.durationMs)})"
				></span>
			{/each}
		{/if}
		<input
			type="range"
			min="0"
			max={Math.max(1, Math.round(clip.durationMs))}
			step="100"
			value={Math.round(clip.timeMs)}
			aria-label="Scrub clip"
			aria-valuetext={stamp(clip.timeMs)}
			oninput={(event) => clip.scrubTo(Number(event.currentTarget.value))}
		/>
	</div>
{/if}
{#if clip.failed}<p class="pc-footnote failed" role="status">3D demo unavailable. Reload to retry.</p>{/if}

<style>
	video {
		width: 100%;
		height: 100%;
		object-fit: cover;
	}
	.failed {
		padding: var(--space-2) var(--space-1) 0;
	}
</style>
