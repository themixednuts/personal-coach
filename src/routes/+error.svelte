<script lang="ts">
	import { page } from '$app/state';
	import { CircleAlert, MapPinOff } from '@lucide/svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';

	/** Not found and service errors (v2 empty state): what happened and one way on. */
	const notFound = $derived(page.status === 404);
</script>

<svelte:head><title>{notFound ? 'Not found' : 'Unavailable'} · Personal Coach</title></svelte:head>

<div class="page">
	<PageHeader title={notFound ? 'Not found' : 'Unavailable'} back={{ href: '/', label: 'Today' }} />
	<div class="pc-empty">
		<span class="pc-empty__icon">
			{#if notFound}<MapPinOff size={24} aria-hidden="true" />{:else}<CircleAlert size={24} aria-hidden="true" />{/if}
		</span>
		<p class="pc-empty__title">{notFound ? 'Nothing lives here' : 'Something went wrong'}</p>
		<p class="pc-empty__body">
			{notFound
				? page.error?.message && page.error.message !== 'Not Found'
					? page.error.message
					: 'This address has no screen. It may have moved.'
				: (page.error?.message ?? 'Reload to try again.')}
		</p>
		<div class="pc-actions">
			<a class="pc-btn pc-btn--primary" href={notFound ? '/' : page.url.pathname + page.url.search} data-sveltekit-reload={notFound ? undefined : true}>{notFound ? 'Go to Today' : 'Reload'}</a>
		</div>
	</div>
</div>
