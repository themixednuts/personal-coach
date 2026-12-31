<script lang="ts">
	/**
	 * "What happened?" (owner, Dec 10: context first). The + on Today (and the desktop sidebar)
	 * opens it. The server lists today's items expected by now that aren't done
	 * (`/v1/schedule/expected`): happening now, due or overdue, earlier, all day.
	 * - An item whose details are all stored has a ready action (today: a career next step): one tap.
	 * - Otherwise the coach doesn't know the details (which sets, what was eaten), says why, and
	 *   links the item's own screen; "Check off" only marks it done.
	 * Then the foods the owner often has around this hour, from their own diary: one tap logs one.
	 * Each tap runs through the action layer as a plain form, so it works without JavaScript.
	 * Below, "Tell the coach".
	 */
	import { enhance, type ActionResult } from '$app/forms';
	import { page } from '$app/state';
	import { Check } from '@lucide/svelte';
	import AgainRow from '#lib/food/AgainRow.svelte';
	import type { Expected } from '#lib/server/agenda.js';
	import type { EatenBefore } from '#lib/server/nutrition.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import TellField from './TellField.svelte';

	let { expected, usual }: { expected: Expected | null; usual: readonly EatenBefore[] } = $props();

	const here = $derived(page.url.pathname + page.url.search);
	const when = (state: string, start: string) =>
		state === 'now' ? 'Now' : state === 'due' ? (start === 'All day' ? 'Due today' : `Due ${start}`) : start === 'Evening' ? 'In the evening' : `Was ${start}`;
	const requestIds = $derived(Object.fromEntries((expected?.items ?? []).map((i) => [i.blockId, crypto.randomUUID()])));

	async function undo(item: Expected['items'][number], tool: string, id: string, requestId: string) {
		// "10:30", or "Mon 10:30" for one of the evening before.
		const time = /\d{2}:\d{2}$/.exec(item.start)?.[0] ?? '';
		const undone =
			tool === 'complete_career_step'
				? await postAction('/career?/reopen', { id, requestId, dueOn: item.day, time })
				: await postAction('/?/done', { id, done: '0', day: item.day, time });
		const fresh = await refreshQuietly('all');
		if (undone.type !== 'success') showToast(problemText(undone, fresh, "Couldn't undo that."));
	}

	/** After a tap: refresh, and offer it back. */
	const ran =
		(item: Expected['items'][number], tool: string) =>
		({ formData }: { formData: FormData }) => {
			const requestId = String(formData.get('requestId'));
			return async ({ result }: { result: ActionResult }) => {
				const fresh = await refreshQuietly('all');
				if (result.type !== 'success') return showToast(problemText(result, fresh, "Couldn't save that."));
				showToast(String(result.data?.message ?? 'Done.'), {
					label: 'Undo',
					run: () => undo(item, tool, String(result.data?.id ?? item.blockId), requestId)
				});
			};
		};
</script>

<Sheet id="what-happened" title="What happened?">
	<section aria-labelledby="expected-h">
		<h3 class="pc-caption label" id="expected-h">{expected ? `Around now · ${expected.around}` : 'Around now'}</h3>
		{#if !expected}
			<p class="pc-section-note">Today's schedule is unavailable, so there's nothing to confirm here.</p>
		{:else if !expected.items.length}
			{#if !usual.length}<p class="pc-section-note">Nothing expected right now.</p>{/if}
		{:else}
			<ul class="pc-card is-flush pc-list">
				{#each expected.items as item (item.blockId)}
					{@const call = item.action ?? item.checkOff}
					<li class="pc-row item">
						<span class="pc-row__body">
							<span class="pc-row__title">{item.title}</span>
							<span class="pc-row__meta">{when(item.state, item.start)}{item.reason ? ` · ${item.reason}` : ''}</span>
							{#if !item.detailsKnown && item.why}<span class="pc-row__meta">{item.why}</span>{/if}
						</span>
						<div class="buttons">
							{#if item.screen}<a class="pc-btn pc-btn--sm" href={item.screen.href}>{item.screen.label}</a>{/if}
							<form method="POST" action="/?/happened" use:enhance={ran(item, call.tool)}>
								<input type="hidden" name="tool" value={call.tool} />
								<input type="hidden" name="input" value={JSON.stringify(call.input)} />
								<input type="hidden" name="requestId" value={requestIds[item.blockId]} />
								<input type="hidden" name="from" value={here} />
								<button class="pc-btn pc-btn--sm pc-btn--primary" aria-label={call.line}
									><Check size={16} aria-hidden="true" />{item.action ? 'Done' : 'Check off'}</button
								>
							</form>
						</div>
					</li>
				{/each}
			</ul>
			{#if expected.failedSources.length}<p class="pc-section-note">Couldn't load: {expected.failedSources.join(', ')}.</p>{/if}
		{/if}
		{#if usual.length}
			<h4 class="pc-caption label" id="often-h">Often around now</h4>
			<ul class="pc-card is-flush pc-list" aria-labelledby="often-h">
				{#each usual as food (food.name)}<AgainRow {food} />{/each}
			</ul>
		{/if}
	</section>

	<section class="tell">
		<TellField id="what-happened-text" />
	</section>
</Sheet>

<style>
	.label {
		margin: var(--space-2) var(--space-1) var(--space-2);
	}
	.item {
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.item .pc-row__body {
		flex: 1 1 12rem;
		min-width: 0;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.tell {
		margin-top: var(--space-5);
	}
</style>
