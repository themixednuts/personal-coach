<script lang="ts">
	import { settingsScreens } from '#lib/shell/screens.js';
	import Split from '#lib/shell/Split.svelte';
	import type { LayoutProps } from './$types.js';

	let { children }: LayoutProps = $props();
</script>

<Split home={{ href: '/more', label: 'Settings' }} items={settingsScreens}>{@render children()}</Split>
