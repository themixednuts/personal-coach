<script lang="ts">
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import type { PageProps } from './$types.js';

	let { data }: PageProps = $props();
</script>

<svelte:head><title>Connect your budget · Money</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Connect your budget" back={{ href: '/more/budget', label: 'Budget' }} />
	<section class="pc-empty" aria-labelledby="callback-h">
		<h2 class="pc-empty__title" id="callback-h">Not connected</h2>
		<p class="pc-empty__body">{data.message}</p>
		<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="/more/budget">Settings › Budget</a></div>
	</section>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
</style>
