<script lang="ts" module>
	/** Placeholder tints for dishes without a photo, in a stable order (v2 dish card). */
	export const tints = ['is-warm', 'is-gold', 'is-green', 'is-blue'] as const;
</script>

<script lang="ts">
	import { CookingPot } from '@lucide/svelte';

	/**
	 * A dish card (v2 `pc-dish`): picture or tinted placeholder with the on-hand and time pills,
	 * then the name, pantry coverage, and the facts the server computed. Nothing is estimated.
	 */
	let {
		href,
		name,
		imageUrl = null,
		tint = 0,
		minutes = null,
		have = null,
		need = null,
		lines = [],
		tags = [],
		wide = false
	}: {
		href: string;
		name: string;
		imageUrl?: string | null;
		tint?: number;
		minutes?: number | null;
		/** On-hand and needed lines; the coverage bar shows only when both are known. */
		have?: number | null;
		need?: number | null;
		/** Short fact lines under the title (missing, protein fit, not counted). */
		lines?: string[];
		tags?: { text: string; tone?: 'protein' | 'good' }[];
		wide?: boolean;
	} = $props();
	const covered = $derived(have !== null && need !== null && need > 0);
</script>

<a class="pc-dish" class:is-wide={wide} {href}>
	<span class="pc-dish__img {tints[tint % tints.length]}">
		<CookingPot size={30} strokeWidth={1.6} aria-hidden="true" />
		{#if imageUrl}<img src={imageUrl} alt="" loading="lazy" decoding="async" onerror={(e) => e.currentTarget.remove()} />{/if}
		{#if covered}<span class="pc-pill pc-pill--good pc-dish__badge">{have}/{need} on hand</span>{/if}
		{#if minutes !== null}<span class="pc-pill pc-dish__time">{minutes} min</span>{/if}
	</span>
	<span class="pc-dish__body">
		<span class="pc-dish__title">{name}</span>
		{#if covered && need !== null && have !== null}
			<span class="pc-dish__cov" aria-hidden="true">
				<span class="pc-cov">{#each Array.from({ length: need }, (_, i) => i < have) as on, i (i)}<i class:is-have={on}></i>{/each}</span>
				<span class="pc-num">{have}/{need}</span>
			</span>
		{/if}
		{#each lines as line (line)}<span class="pc-dish__meta">{line}</span>{/each}
		{#if tags.length}
			<span class="pc-tags">
				{#each tags as tag (tag.text)}<span class="pc-pill" class:pc-pill--protein={tag.tone === 'protein'} class:pc-pill--good={tag.tone === 'good'}>{tag.text}</span>{/each}
			</span>
		{/if}
	</span>
</a>

<style>
	.pc-dish__img > :global(svg) {
		position: relative;
	}
	.pc-dish__img .pc-pill {
		position: absolute;
		z-index: 1;
	}
	.pc-dish__time {
		background: var(--surface);
	}
</style>
