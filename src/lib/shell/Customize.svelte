<script lang="ts">
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { ChevronDown, ChevronUp } from '@lucide/svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { tabById, type TabId } from '#lib/workspaces.js';

	/** Tabs (StCustomize, owner Dec 10: tab order only): the order of the five tabs. */
	let { tabs }: { tabs: readonly TabId[] } = $props();

	const here = $derived(page.url.pathname + page.url.search);
	const failed = () =>
		async ({ result, update }: { result: { type: string; data?: Record<string, unknown> }; update: () => Promise<void> }) => {
			if (result.type === 'failure') showToast(String(result.data?.message ?? "Couldn't save. Try again."));
			await update();
		};
</script>

<Sheet id="customize" title="Tab order" closeLabel="Done">
	<section aria-labelledby="tab-order-h">
		<h3 class="pc-caption label" id="tab-order-h">Tab order · all five stay visible</h3>
		<form class="pc-card is-flush pc-list" method="POST" action="/more?/tabs" use:enhance={failed}>
			<input type="hidden" name="to" value={here} />
			{#each tabs as id, i (id)}
				{@const tab = tabById(id)}
				{#if tab}
					<div class="pc-row">
						<span class="pc-thumb is-sm"><tab.icon size={20} aria-hidden="true" /></span>
						<span class="pc-row__body pc-row__title">{tab.label}</span>
						<button class="pc-iconbtn" name="move" value="{id}:-1" disabled={i === 0} aria-label="Move {tab.label} up">
							<ChevronUp size={20} aria-hidden="true" />
						</button>
						<button class="pc-iconbtn" name="move" value="{id}:1" disabled={i === tabs.length - 1} aria-label="Move {tab.label} down">
							<ChevronDown size={20} aria-hidden="true" />
						</button>
					</div>
				{/if}
			{/each}
		</form>
	</section>

	<a class="pc-btn pc-btn--lg settings" href="/more">All settings</a>
</Sheet>

<style>
	.label {
		margin: var(--space-2) var(--space-1) var(--space-2);
	}
	.pc-iconbtn:disabled {
		opacity: 0.3;
	}
	.settings {
		margin-top: var(--space-2);
	}
</style>
