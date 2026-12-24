<script lang="ts" generics="T">
	/**
	 * One thing to try: a picture that answers to its controls, and what it shows in words.
	 * Without JavaScript the `frames` stand in for it: the same pictures at the moments that
	 * matter, each with its words.
	 */
	import type { Snippet } from 'svelte';
	import { Check, TriangleAlert } from '@lucide/svelte';
	import { prefersReducedMotion } from 'svelte/motion';
	import type { Reading } from './reading.js';

	let {
		title,
		level,
		tint,
		now,
		moving = false,
		reading,
		frames,
		picture,
		controls
	}: {
		title: string;
		level: 2 | 3;
		tint: 'warm' | 'green' | 'blue';
		now: T;
		/** The picture has a life of its own: flames, bubbles. */
		moving?: boolean;
		reading: Reading;
		frames: readonly { show: T; reading: Reading }[];
		/** What to show, its words for a screen reader, and seconds for what moves by itself. */
		picture: Snippet<[T, string, number]>;
		controls: Snippet;
	} = $props();

	// One clock drives all the motion. CSS animations would put every flame and bubble on its own
	// layer, which is heavy on a phone and breaks the sheet's round corners in Chrome.
	let time = $state(0);
	let shown = $state<HTMLElement>();
	$effect(() => {
		if (!moving || !shown || prefersReducedMotion.current) return;
		let frame = 0;
		let last = 0;
		const tick = (at: number) => {
			frame = requestAnimationFrame(tick);
			// 30 a second is smooth enough for bubbles.
			if (at - last < 32) return;
			time += Math.min(0.1, (at - last) / 1000);
			last = at;
		};
		const seen = new IntersectionObserver(([entry]) => {
			cancelAnimationFrame(frame);
			if (entry.isIntersecting) frame = requestAnimationFrame(tick);
		});
		seen.observe(shown);
		return () => {
			seen.disconnect();
			cancelAnimationFrame(frame);
		};
	});

	const describe = (r: Reading) => `${r.title}. ${r.text}`;
</script>

{#snippet words(r: Reading)}
	<span class="pc-pill" class:pc-pill--good={r.tone === 'right'} class:pc-pill--soon={r.tone === 'over'}>
		{#if r.tone === 'right'}<Check size={13} strokeWidth={3} aria-hidden="true" />{:else if r.tone === 'over'}<TriangleAlert size={13} aria-hidden="true" />{/if}{r.word}
	</span>
	<p class="what">{r.title}</p>
	<p class="pc-callout">{r.text}</p>
{/snippet}

<section class="pc-card is-flush scene">
	<svelte:element this={`h${level}`} class="pc-headline title">{title}</svelte:element>
	<div class="live">
		<div class="picture {tint}" bind:this={shown}>{@render picture(now, reading.title, time)}</div>
		<div class="words" aria-live="polite">
			{#key reading.id}<div>{@render words(reading)}</div>{/key}
		</div>
		<div class="controls">{@render controls()}</div>
	</div>
	<noscript>
		<ol class="frames">
			{#each frames as frame (frame.reading.id)}
				<li>
					<div class="picture {tint}">{@render picture(frame.show, describe(frame.reading), 0)}</div>
					<div class="words">{@render words(frame.reading)}</div>
				</li>
			{/each}
		</ol>
	</noscript>
</section>

<style>
	.title {
		padding: var(--space-4) var(--space-4) var(--space-3);
	}
	.picture {
		overflow: hidden;
	}
	.picture > :global(svg) {
		display: block;
	}
	.warm {
		background: var(--accent-tint);
	}
	.green {
		background: var(--positive-tint);
	}
	.blue {
		background: var(--energy-tint);
	}
	.words {
		padding: var(--space-3) var(--space-4) 0;
	}
	/* Room for the longest words, so the controls stay under the finger as they change. */
	.live > .words {
		min-height: 126px;
	}
	.what {
		margin-top: 6px;
		font-size: 17px;
		line-height: 23px;
		font-weight: 600;
		text-wrap: balance;
	}
	.what + p {
		margin-top: 2px;
	}
	.controls {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-4);
		padding: var(--space-3) var(--space-4) var(--space-4);
	}
	.frames {
		display: grid;
		grid-template-columns: repeat(auto-fill, minmax(min(100%, 15rem), 1fr));
		gap: var(--space-4);
		padding: 0 var(--space-4) var(--space-4);
	}
	.frames .picture {
		border-radius: var(--radius-md);
	}
	.frames .words {
		padding-inline: 0;
	}
	.scene {
		container-type: inline-size;
	}
	/* With room, the picture sits beside its words and controls: one exercise fits the screen. */
	@container (min-width: 42rem) {
		.live {
			display: grid;
			grid-template: auto minmax(0, 1fr) / minmax(0, 1.3fr) minmax(0, 1fr);
			padding: 0 var(--space-4) var(--space-4);
			column-gap: var(--space-6);
		}
		.live > .picture {
			grid-row: 1 / -1;
			align-self: start;
			border-radius: var(--radius-md);
		}
		.live > :is(.words, .controls) {
			padding-inline: 0;
		}
		.live > .words {
			min-height: 170px;
			padding-top: 0;
		}
		.live > .controls {
			align-content: start;
			padding-bottom: 0;
		}
		.what {
			font-size: 20px;
			line-height: 26px;
		}
	}
	@media (scripting: none) {
		.scene .live {
			display: none;
		}
	}
</style>
