<script lang="ts">
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import BeforeAfter from '../../../lib/media/BeforeAfter.svelte';
	import LocalVideo from '../../../lib/media/LocalVideo.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
</script>

<svelte:head><title>Progress · Train</title></svelte:head>

<div class="page progress">
	<PageHeader title="Progress" back={{ href: '/train/body', label: 'Body' }} />
	{#if !data.photos || !data.clips}
		<p class="helper">Couldn't load saved photos and clips. Reload to try again.</p>
	{/if}
	{#if form?.message}<p class="helper" role="alert">{form.message}</p>{/if}
	<div class="media">
		<LocalVideo title="Technique clip" level={2} timing clips={data.clips ?? []} />
		<BeforeAfter
			title="Progress photos"
			level={2}
			labels={['Baseline', 'Follow-up']}
			dated
			photos={data.photos ?? []}
			requestIds={data.requestIds}
		/>
	</div>
</div>

<style>
	.progress {
		max-width: 68rem;
	}
	.helper {
		margin-top: var(--space-2);
		color: var(--ink-3);
	}
	.media {
		display: grid;
		gap: var(--space-8);
		align-items: start;
		margin-top: var(--space-6);
	}
	@media (min-width: 68rem) {
		.media {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
	}
</style>
