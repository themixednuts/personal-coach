<script lang="ts">
	import { page } from '$app/state';
	import type { Snippet } from 'svelte';

	/**
	 * Settings-style areas on a wide screen: the list of screens beside the open one, so moving
	 * between them never goes back and forth. Narrower screens show the open page alone.
	 */
	let {
		home,
		items,
		children
	}: { home: { href: string; label: string }; items: readonly { href: string; label: string }[]; children: Snippet } = $props();
	const path = $derived(page.url.pathname);
	const isOpen = (href: string) => path === href || path.startsWith(`${href}/`);
</script>

<div class="split" data-home={path === home.href}>
	<nav aria-label={home.label}>
		<a class="home" href={home.href} aria-current={path === home.href ? 'page' : undefined}>{home.label}</a>
		{#each items as item (item.href)}
			<a class="item" href={item.href} aria-current={isOpen(item.href) ? 'page' : undefined}>{item.label}</a>
		{/each}
	</nav>
	<div class="open">{@render children()}</div>
</div>

<style>
	nav {
		display: none;
	}
	@media (min-width: 72rem) {
		.split {
			display: grid;
			grid-template-columns: 232px minmax(0, 1fr);
			align-items: start;
			padding-left: var(--space-8);
		}
		nav {
			position: sticky;
			top: var(--space-6);
			display: grid;
			gap: 2px;
			margin-top: var(--space-6);
			padding: var(--space-2);
			border-radius: var(--radius-lg);
			background: var(--surface);
			box-shadow: var(--shadow-card);
		}
		nav a {
			display: flex;
			align-items: center;
			min-height: var(--tap);
			padding: var(--space-2) var(--space-3);
			border-radius: var(--radius-sm);
			color: var(--ink-2);
			font-size: 15px;
			line-height: 20px;
			font-weight: 600;
			text-decoration: none;
		}
		nav .home {
			color: var(--ink);
			font-weight: 700;
		}
		nav a:hover,
		nav a[aria-current='page'] {
			background: var(--surface-2);
			color: var(--ink);
		}
		/* The list is beside the page: no link back to it, and the home screen drops its copy. */
		.open :global(:is(.pc-back[data-to='home'], [data-in-split])) {
			display: none;
		}
	}
</style>
