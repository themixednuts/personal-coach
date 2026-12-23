<script lang="ts" module>
	import type { Component } from 'svelte';

	export type PrimaryAction = {
		/** Visible label and accessible name. */
		label: string;
		/** Works without JavaScript: a page, or `#sheet-id` for a Sheet. */
		href: string;
		icon?: Component<{ size?: number; strokeWidth?: number; 'aria-hidden'?: boolean | 'true' }>;
		onclick?: (event: MouseEvent) => void;
	};
</script>

<script lang="ts">
	import { ChevronLeft } from '@lucide/svelte';
	import type { Snippet } from 'svelte';

	/**
	 * A screen's heading (design system v2).
	 * - Tab roots (no `back`): the shell shows the large title and sub-tabs, so this shows only the
	 *   screen's tools, plus a subject title when `hero` is set.
	 * - Deeper screens (`back`): the navbar (back to the parent, title once the page scrolls, tools), then the
	 *   subject title. Wide screens show the back link above the title.
	 */
	type Props = {
		title: string;
		/** One quiet line above the title (a date, a count, the gear). */
		subtitle?: string;
		back?: { href: string; label: string };
		actions?: Snippet;
		/** The screen's main action, shown as a small pill with the tools. */
		primary?: PrimaryAction;
		hero?: boolean;
	};

	let { title, subtitle, back, actions, primary, hero = false }: Props = $props();
	const PrimaryIcon = $derived(primary?.icon);

	// The bar repeats the title only once the title itself has scrolled under it. Without
	// JavaScript the bar stays bare; it takes the same room either way.
	let heading = $state<HTMLElement>();
	let covered = $state(false);
	$effect(() => {
		if (!heading) return;
		const observer = new IntersectionObserver(
			([entry]) => (covered = !entry.isIntersecting && entry.boundingClientRect.top < 56),
			{ rootMargin: '-56px 0px 0px' }
		);
		observer.observe(heading);
		return () => observer.disconnect();
	});
</script>

{#snippet tools()}
	{#if actions || primary}
		<div class="tools">
			{@render actions?.()}
			{#if primary}
				<a class="pc-btn pc-btn--sm pc-btn--primary" href={primary.href} onclick={primary.onclick}>
					{#if PrimaryIcon}<PrimaryIcon size={16} strokeWidth={2.5} aria-hidden="true" />{/if}
					{primary.label}
				</a>
			{/if}
		</div>
	{/if}
{/snippet}

{#if back}
	<header class="pc-navbar">
		<a class="pc-back" href={back.href} data-to={back.href === '/more' || back.href === '/train/plan' ? 'home' : undefined}><ChevronLeft size={22} aria-hidden="true" />{back.label}</a>
		<span class="pc-navbar__title" class:covered aria-hidden="true">{title}</span>
		<div class="pc-navbar__end">{@render tools()}</div>
	</header>
	<div class="pc-head">
		{#if subtitle}<p class="pc-head__kicker">{subtitle}</p>{/if}
		<h1 class="pc-title" bind:this={heading}>{title}</h1>
	</div>
{:else if hero || subtitle || actions || primary}
	<div class="lens-head">
		{#if hero}
			<div>
				{#if subtitle}<p class="pc-head__kicker">{subtitle}</p>{/if}
				<h2 class="pc-title">{title}</h2>
			</div>
		{:else if subtitle}
			<p class="pc-head__kicker">{subtitle}</p>
		{/if}
		{@render tools()}
	</div>
{/if}

<style>
	.pc-navbar {
		margin: 0 calc(var(--space-4) * -1) var(--space-2);
	}
	.pc-navbar__title {
		opacity: 0;
		transition: opacity 0.15s var(--ease);
	}
	.pc-navbar__title.covered {
		opacity: 1;
	}
	.tools {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-left: auto;
	}
	.lens-head {
		display: flex;
		align-items: end;
		gap: var(--space-3);
		padding: 0 var(--space-1) var(--space-4);
	}
	@media (min-width: 60rem) {
		.pc-navbar {
			position: static;
			display: flex;
			margin: var(--space-6) 0 var(--space-4);
			padding: 0;
			background: none;
		}
		.pc-back {
			margin-left: calc(var(--space-2) * -1);
			color: var(--done);
		}
		.pc-navbar__title {
			display: none;
		}
		.pc-navbar__end {
			margin-left: auto;
		}
	}
</style>
