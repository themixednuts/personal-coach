<script lang="ts">
	import { ChevronsRight, Pause, Play } from '@lucide/svelte';
	import type { Clip } from './clip.svelte.js';
	import { fragmentHref, stamp } from './cues.js';

	/**
	 * The clip's catalog keyframes. Tapping one jumps there and holds; while playing, the reached
	 * one is marked. Without JavaScript each is a link that opens the clip at that second.
	 * `rows` for detail screens (StCues); `chips` (a scrolling row plus the current cue) for a
	 * workout (StSession).
	 */
	let { clip, name, layout = 'rows' }: { clip: Clip; name: string; layout?: 'rows' | 'chips' } = $props();
	const uid = $derived(name.toLowerCase().replace(/[^a-z0-9]+/g, '-'));
	const cues = $derived(clip.cues);
</script>

{#if cues.length}
	{#if layout === 'chips'}
		<ol class="pc-chips is-scroll chips" aria-label="{name} keyframes">
			{#if clip.hydrated}
				<li>
					<button type="button" class="pc-chip play" onclick={() => clip.toggle()}>
						{#if clip.stepping}<ChevronsRight size={14} aria-hidden="true" />{:else if clip.playing}<Pause size={14} fill="currentColor" aria-hidden="true" />{:else}<Play size={14} fill="currentColor" aria-hidden="true" />{/if}{clip.stepping ? 'Next' : clip.playing ? 'Pause' : 'Play'}
					</button>
				</li>
			{/if}
			{#each cues as cue, i (cue.atMs)}
				<li>
					{#if clip.hydrated}
						<button
							type="button"
							class="pc-chip is-soft"
							class:is-accent={i === clip.current}
							aria-current={i === clip.current ? 'step' : undefined}
							onclick={() => clip.seek(i)}><span class="pc-num">{stamp(cue.atMs)}</span>{cue.label}</button
						>
					{:else}
						<a class="pc-chip is-soft" href={fragmentHref(clip.src, cue.atMs)}
							><span class="pc-num">{stamp(cue.atMs)}</span>{cue.label} · {cue.cue}</a
						>
					{/if}
				</li>
			{/each}
		</ol>
		{#if clip.hydrated}<p class="cuenow"><span>{cues[clip.current].label}</span> · {cues[clip.current].cue}</p>{/if}
	{:else}
		<section aria-labelledby="{uid}-cues-h">
			<div class="pc-sh"><h2 class="pc-sh__title" id="{uid}-cues-h">Keyframes</h2><span class="pc-sh__meta">tap to jump</span></div>
			<ol class="pc-card is-flush pc-list" aria-label="{name} keyframes">
				{#each cues as cue, i (cue.atMs)}
					<li>
						{#if clip.hydrated}
							<button
								type="button"
								class="pc-row pc-cue"
								aria-current={i === clip.current ? 'step' : undefined}
								onclick={() => clip.seek(i)}
							>
								<span class="pc-cue__stamp">{stamp(cue.atMs)}</span>
								<span class="pc-row__body">
									<span class="pc-row__title">{cue.label}</span>
									<span class="pc-row__sub">{cue.cue}</span>
								</span>
							</button>
						{:else}
							<a class="pc-row pc-cue" href={fragmentHref(clip.src, cue.atMs)}>
								<span class="pc-cue__stamp">{stamp(cue.atMs)}</span>
								<span class="pc-row__body">
									<span class="pc-row__title">{cue.label}</span>
									<span class="pc-row__sub">{cue.cue}</span>
								</span>
							</a>
						{/if}
					</li>
				{/each}
			</ol>
		</section>
	{/if}
	<p class="pc-sr" role="status">{clip.announced}</p>
{/if}

<style>
	.chips {
		margin-block: var(--space-3);
	}
	/* Beside other content there is no screen edge to scroll under. */
	@media (min-width: 48rem) {
		.chips {
			flex-wrap: wrap;
			margin-inline: 0;
			padding-inline: 0;
		}
	}
	.chips .pc-num {
		font-size: 12px;
		font-weight: 600;
		opacity: 0.8;
	}
	/* On the accent fill a dimmed stamp falls under 4.5:1. */
	.chips .is-accent .pc-num {
		opacity: 1;
	}
	.play {
		background: var(--ink);
		box-shadow: none;
		color: var(--surface);
	}
	.play:hover {
		background: var(--ink);
		opacity: 0.88;
	}
	.cuenow {
		margin-top: var(--space-3);
		font-size: 15px;
		line-height: 20px;
		font-weight: 600;
	}
	.cuenow span {
		color: var(--accent);
	}
	button.pc-cue {
		width: 100%;
	}
</style>
