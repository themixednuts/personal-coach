<script lang="ts">
	import { planScreens } from '#lib/shell/screens.js';
	import Split from '#lib/shell/Split.svelte';
	import type { LayoutProps } from './$types.js';

	let { children }: LayoutProps = $props();
</script>

<Split home={{ href: '/train/plan', label: 'My plan' }} items={planScreens}>{@render children()}</Split>
