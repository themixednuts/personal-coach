<script lang="ts">
	import { enhance } from '$app/forms';
	import { Ban, ChevronRight, Star } from '@lucide/svelte';
	import PageHeader from '#lib/ui/PageHeader.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const groups = $derived(
		[
			{ pref: 'prefer', title: 'Preferred', icon: Star, rows: data.rows.filter((r) => r.pref === 'prefer') },
			{ pref: 'exclude', title: 'Excluded', icon: Ban, rows: data.rows.filter((r) => r.pref === 'exclude') }
		].filter((g) => g.rows.length)
	);
</script>

<svelte:head><title>Exercise preferences · My plan</title></svelte:head>

<div class="page narrow">
	<PageHeader title="Exercise preferences" back={{ href: '/train/plan', label: 'My plan' }} />

	{#if form?.message}<p class="field-error" role="alert">{form.message}</p>{/if}

	{#each groups as group (group.pref)}
		<section class="group" aria-labelledby="{group.pref}-h">
			<h2 class="pc-sh" id="{group.pref}-h">{group.title}</h2>
			<ul class="pc-card is-flush pc-list">
				{#each group.rows as row (row.id)}
					<li class="row">
						<a class="pc-row" href="/train/exercises/{encodeURIComponent(row.id)}">
							<span class="pc-row__lead" aria-hidden="true"><group.icon size={18} /></span>
							<span class="pc-row__body"><span class="pc-row__title">{row.name}</span></span>
						</a>
						<form
							method="POST"
							action="?/clear"
							use:enhance={() =>
								async ({ result, update }) => {
									if (result.type === 'failure') showToast(String(result.data?.message ?? "Couldn't save. Try again."));
									else if (result.type === 'success') showToast(`Cleared ${row.name}.`);
									await update();
								}}
						>
							<input type="hidden" name="id" value={row.id} />
							<button class="pc-btn pc-btn--plain pc-btn--sm" aria-label="Clear {row.name}">Clear</button>
						</form>
					</li>
				{/each}
			</ul>
		</section>
	{:else}
		<p class="pc-card is-flush empty">No preferences yet. Prefer or exclude an exercise from its page.</p>
	{/each}

	<ul class="pc-card is-flush pc-list browse">
		<li>
			<a class="pc-row" href="/train/exercises">
				<span class="pc-row__body"><span class="pc-row__title">Browse exercises</span></span>
				<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
			</a>
		</li>
	</ul>
</div>

<style>
	.narrow {
		max-width: 42rem;
	}
	.group + .group {
		margin-top: var(--space-6);
	}
	.row {
		display: flex;
		align-items: center;
		padding-inline-end: var(--space-2);
	}
	.row .pc-row {
		flex: 1;
		min-width: 0;
	}
	.pc-row__lead {
		color: var(--ink-3);
	}
	.empty {
		padding: var(--space-4);
		color: var(--ink-2);
	}
	.browse {
		margin-top: var(--space-6);
	}
	.field-error {
		margin-bottom: var(--space-3);
		color: var(--danger);
		font-size: var(--fs-footnote);
	}
</style>
