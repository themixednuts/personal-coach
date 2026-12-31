<script lang="ts" module>
	import type { Agenda } from '#lib/server/agenda.js';

	export type LineBlock = Agenda['blocks'][number];

	/**
	 * TODO(server): schedule blocks carry one `title` ("Company: step"). Separate title and detail
	 * fields would replace this split; until then Career's "Company: step" splits on the first ": ".
	 */
	export function splitTitle(title: string, area: string) {
		if (area !== 'career') return { title, detail: null as string | null };
		const at = title.indexOf(': ');
		return at > 0
			? { title: title.slice(at + 2), detail: title.slice(0, at) }
			: { title, detail: null as string | null };
	}

	/** Where a block's one action goes. */
	export const actionHref = (href: string) => href.replace(/^\/fitness(?=[/?#]|$)/, '/train');

	/** "in 42 min", "now", "done", "due today" or nothing, from the server's states. */
	export function dueText(block: LineBlock, agenda: Pick<Agenda, 'nextActionId' | 'nextActionWhen'>) {
		if (block.done) return 'done';
		if (block.state === 'past') return '';
		if (block.state === 'now') return 'now';
		if (block.id === agenda.nextActionId && agenda.nextActionWhen) return agenda.nextActionWhen;
		if (block.state === 'due') return 'due today';
		return '';
	}
</script>

<script lang="ts">
	import { enhance, type ActionResult } from '$app/forms';
	import { Check } from '@lucide/svelte';
	import { postAction, problemText } from '#lib/ui/action.js';
	import { refreshQuietly } from '#lib/ui/connection.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { areaMeta } from '#lib/workspaces.js';

	/**
	 * The day's schedule (v2 agenda): one row per block with the Now rule where the server's
	 * states put it. Past/now/next and done come from the server; this never compares clocks.
	 * Done blocks fold to one line; planned blocks have a check circle that sets and clears
	 * (`/?/done`).
	 */
	let {
		agenda,
		selected = null,
		label = 'Schedule',
		day,
		hrefFor = (block) => `/?item=${encodeURIComponent(block.id)}`
	}: {
		agenda: Pick<Agenda, 'blocks' | 'clock' | 'hasCurrent' | 'nextActionId' | 'nextActionWhen'>;
		selected?: string | null;
		label?: string;
		/** The blocks' day when it isn't today, so that Undo puts a step back on it. */
		day?: string;
		hrefFor?: (block: LineBlock) => string;
	} = $props();

	// All-day items lead the day, open ones first; the rest keep the server's order, with the
	// evening's at the end.
	const untimed = (b: LineBlock) => !/^\d/.test(b.start);
	const allDay = (b: LineBlock) => untimed(b) && b.start !== 'Evening';
	const blocks = $derived([
		...agenda.blocks.filter((b) => allDay(b) && !b.done),
		...agenda.blocks.filter((b) => allDay(b) && b.done),
		...agenda.blocks.filter((b) => !allDay(b))
	]);
	const nowIndex = $derived.by(() => {
		if (agenda.hasCurrent) return -1;
		const at = blocks.findIndex((b) => !allDay(b) && (b.state === 'next' || b.state === 'later' || b.state === 'now'));
		return at < 0 ? blocks.length : at;
	});
	const tone = (block: LineBlock) =>
		block.done ? 'is-done' : block.state === 'past' ? 'is-past' : block.state === 'now' || block.state === 'next' ? 'is-soon' : '';
	const check =
		(block: LineBlock, done: boolean) =>
		() =>
			async ({ result }: { result: ActionResult }) => {
				const fresh = await refreshQuietly('coach:agenda');
				if (result.type !== 'success')
					return showToast(problemText(result, fresh, done ? "Couldn't mark it done." : "Couldn't undo that."));
				if (done)
					showToast(`Done · ${splitTitle(block.title, block.area).title}`, {
						label: 'Undo',
						run: async () => {
							// A finished career step is a new block, so the answer says which check to clear.
							const id = String(result.data?.id ?? block.id);
							const undone = await postAction('/?/done', { id, done: '0', time: block.start, ...(day ? { day } : {}) });
							const back = await refreshQuietly('coach:agenda');
							if (undone.type !== 'success') showToast(problemText(undone, back, "Couldn't undo that."));
						}
					});
			};
</script>

{#snippet tick(block: LineBlock, title: string)}
	{#if block.kind === 'block'}
		<form class="tick" method="POST" action="/?/done" use:enhance={check(block, !block.done)}>
			<input type="hidden" name="id" value={block.id} />
			<input type="hidden" name="done" value={block.done ? '0' : '1'} />
			<button class="pc-tick" class:is-on={block.done} aria-label="Mark {title} {block.done ? 'not done' : 'done'}"
				><Check size={16} strokeWidth={3} aria-hidden="true" /></button
			>
		</form>
	{/if}
{/snippet}

{#snippet nowRule()}
	<li class="pc-now" aria-label="Now, {agenda.clock}">
		<span class="pc-now__time">{agenda.clock}</span><span class="pc-now__dot"></span><span class="pc-now__rule"></span>
	</li>
{/snippet}

<ol class="pc-agenda" aria-label={label}>
	{#each blocks as block, index (block.id)}
		{#if index === nowIndex}{@render nowRule()}{/if}
		{@const meta = areaMeta(block.area)}
		{@const text = splitTitle(block.title, block.area)}
		{@const when = dueText(block, agenda)}
		{@const sub = [text.detail, block.minutes !== null ? `${block.minutes} min` : null].filter(Boolean).join(' · ')}
		{#if block.done}
			<li class="pc-ag is-done folded">
				<span class="pc-ag__time" class:all-day={untimed(block)}>{block.start}</span>
				<span class="pc-ag__dot" aria-hidden="true"></span>
				<div class="fold">
					<a class="pc-ag__hit" href={hrefFor(block)}><span class="pc-ag__title">{text.title}</span></a>
					{#if block.kind !== 'block'}<span class="pc-pill pc-pill--done">Done</span>{/if}
				</div>
				{@render tick(block, text.title)}
			</li>
		{:else}
		<li class="pc-ag {tone(block)}" class:is-sel={selected === block.id} aria-current={block.state === 'now' ? 'time' : undefined}>
			<span class="pc-ag__time" class:all-day={untimed(block)}>{block.start}</span>
			<span class="pc-ag__dot" aria-hidden="true"></span>
			<div>
				<a class="pc-ag__hit" href={hrefFor(block)} aria-current={selected === block.id ? 'true' : undefined}>
					<span class="pc-caption">{meta.label}</span>
					<span class="pc-ag__title">{text.title}</span>
					{#if sub}<span class="pc-ag__sub">{sub}</span>{/if}
					{#if block.reason}<span class="pc-ag__reason">{block.reason}</span>{/if}
					{#if block.kind === 'reminder' || block.kind === 'calendarEvent'}<span class="pc-ag__sub">{block.kind === 'reminder' ? 'Reminder' : 'Calendar'} · read-only</span>{/if}
				</a>
				{#if when || (block.action && block.state !== 'past')}
					<div class="pc-ag__meta">
						{#if when}<span class="pc-pill pc-pill--soon">{when}</span>{/if}
						{#if block.action && block.state !== 'past'}
							<a
								class="pc-btn pc-btn--sm"
								class:pc-btn--accent={block.state === 'now' || block.state === 'next'}
								href={actionHref(block.action.href)}>{block.action.label}</a
							>
						{/if}
					</div>
				{/if}
			</div>
			{@render tick(block, text.title)}
		</li>
		{/if}
	{/each}
	{#if nowIndex === blocks.length && blocks.length}{@render nowRule()}{/if}
</ol>

<style>
	.pc-agenda {
		position: relative;
		padding: var(--space-1) 0;
	}
	.pc-agenda::before {
		content: '';
		position: absolute;
		top: 28px;
		bottom: 28px;
		left: 78px;
		width: 2px;
		border-radius: 1px;
		background: var(--hairline);
	}
	.pc-ag,
	.pc-now {
		position: relative;
		display: grid;
		grid-template-columns: 44px 14px minmax(0, 1fr) auto;
		column-gap: var(--space-3);
	}
	.pc-ag {
		padding: var(--space-3) var(--space-4);
	}
	.pc-ag__time {
		color: var(--ink-2);
		font-size: 14px;
		line-height: 22px;
		font-weight: 700;
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	.pc-ag__time.all-day {
		font-size: 12px;
		letter-spacing: -0.02em;
		white-space: nowrap;
	}
	.pc-ag__dot {
		position: relative;
		z-index: 1;
		width: 12px;
		height: 12px;
		margin: 5px auto 0;
		border-radius: var(--radius-full);
		background: var(--surface);
		box-shadow: inset 0 0 0 2.5px var(--line);
	}
	.pc-ag__hit {
		display: block;
		margin: 0 calc(var(--space-2) * -1);
		padding: 0 var(--space-2);
		border-radius: var(--radius-sm);
		color: var(--ink);
		text-decoration: none;
	}
	.pc-ag__hit:hover {
		background: var(--surface-2);
	}
	.pc-ag__title {
		display: block;
		font-size: 16px;
		line-height: 22px;
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.pc-ag__sub {
		display: block;
		margin-top: 1px;
		color: var(--ink-2);
		font-size: 14px;
		line-height: 20px;
	}
	.pc-ag__meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px;
		margin-top: 6px;
	}
	/* Server-written action labels can be long: let them wrap instead of overflowing. */
	.pc-ag__meta .pc-btn {
		max-width: 100%;
		height: auto;
		min-height: var(--control);
		padding-block: var(--space-2);
		white-space: normal;
		text-align: left;
	}
	.pc-ag__reason {
		display: block;
		margin-top: 2px;
		color: var(--ink-3);
		font-size: 12px;
		line-height: 16px;
		font-weight: 500;
	}
	.tick .pc-tick {
		border-radius: var(--radius-full);
		color: transparent;
	}
	.tick .pc-tick.is-on {
		color: var(--surface);
	}
	.tick .pc-tick:not(.is-on):hover {
		box-shadow: inset 0 0 0 2px var(--done);
		color: var(--done);
	}
	.folded {
		padding-block: var(--space-2);
	}
	.fold {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
	}
	.fold .pc-ag__hit {
		margin-block: calc(var(--space-2) * -1);
		padding-block: 11px;
		flex: 0 1 auto;
		min-width: 0;
	}
	.fold .pc-ag__title {
		overflow: hidden;
		color: var(--ink-3);
		white-space: nowrap;
		text-overflow: ellipsis;
	}
	.folded {
		align-items: center;
	}
	.folded .pc-ag__dot {
		margin-top: 0;
	}
	@media (max-width: 22rem) {
		.fold .pc-pill {
			display: none;
		}
	}
	.pc-ag.is-past .pc-ag__title,
	.pc-ag.is-past .pc-ag__time {
		color: var(--ink-2);
	}
	.pc-ag.is-done .pc-ag__dot {
		background: var(--done);
		box-shadow: none;
	}
	.pc-ag.is-done :is(.pc-ag__title, .pc-ag__time) {
		color: var(--ink-3);
	}
	.pc-ag.is-soon .pc-ag__dot {
		background: var(--accent);
		box-shadow: 0 0 0 4px var(--accent-tint);
	}
	.pc-ag.is-soon .pc-ag__time {
		color: var(--accent);
	}
	.pc-ag.is-sel {
		background: var(--surface-2);
	}
	.pc-now {
		align-items: center;
		padding: 2px var(--space-4);
	}
	.pc-now__time {
		color: var(--accent);
		font-size: 12px;
		font-weight: 800;
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	.pc-now__dot {
		position: relative;
		z-index: 1;
		width: 8px;
		height: 8px;
		margin: 0 auto;
		border-radius: var(--radius-full);
		background: var(--accent);
	}
	.pc-now__rule {
		height: 2px;
		border-radius: 1px;
		background: var(--accent);
	}
</style>
