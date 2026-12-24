<script lang="ts">
	/**
	 * Money › Plan (StFinEmpty / StFinSample): a month of the owner's budget, live from ynab-rs.
	 * Not connected (any state): the state in the server's words and no figures. Connected: Ready
	 * to Assign, envelopes with their targets, a category sheet to assign, move and set targets,
	 * and auto-assign with a preview first. Cash entries wait here (never in a balance) until the
	 * owner picks their details in Waiting to sync.
	 */
	import { enhance, type SubmitFunction } from '$app/forms';
	import { ChevronLeft, ChevronRight, Plus, ShoppingBasket, Sparkles } from '@lucide/svelte';
	import MoneyGate from '#lib/money/MoneyGate.svelte';
	import SyncStrip from '#lib/money/SyncStrip.svelte';
	import { ago, dayLabel, shiftMonth, strategyText, targetKindText } from '#lib/money/labels.js';
	import { keyFor, submitChange } from '#lib/money/submit.js';
	import { amountInput, money as format } from '#lib/money.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import type { PageProps } from './$types.js';

	let { data, form }: PageProps = $props();
	const view = $derived(data.view);
	const plan = $derived(view.data?.plan ?? null);
	const currency = $derived(view.summary.currency);
	const money = (value: number, signed = false) => format(value, { currency, signed });
	const revision = $derived(view.revision ?? plan?.revision ?? null);
	const canWrite = $derived(view.summary.canWrite);

	const failedForm = $derived(form && 'form' in form && 'message' in form ? String(form.form) : null);
	const failure = $derived(form && 'message' in form ? String(form.message) : null);
	const reason = $derived(form && 'reason' in form && form.reason ? String(form.reason) : null);
	const preview = $derived(form && 'preview' in form ? form.preview : null);
	const previewRevision = $derived(form && 'preview' in form ? (form.revision ?? revision) : revision);
	const expenseDraft = $derived(form && 'expense' in form ? form.expense : null);

	const groups = $derived(
		(plan?.groups ?? [])
			.filter((g) => !g.hidden)
			.map((g) => ({ ...g, categories: g.categories.filter((c) => !c.hidden) }))
			.filter((g) => g.categories.length)
	);
	const categories = $derived(groups.flatMap((g) => g.categories));
	const overspent = $derived(categories.filter((c) => c.availableMilliunits < 0));
	/** Where an overspent category can be covered from: what still has money, most first. */
	const sources = $derived([
		...(plan && plan.readyToAssignMilliunits > 0 ? [{ id: 'rta', name: 'Ready to assign', left: plan.readyToAssignMilliunits }] : []),
		...categories
			.filter((c) => c.kind === 'spending' && c.availableMilliunits > 0)
			.toSorted((a, b) => b.availableMilliunits - a.availableMilliunits)
			.map((c) => ({ id: c.id, name: c.name, left: c.availableMilliunits }))
	]);
	const targets = $derived(new Map((view.data?.targets.targets ?? []).map((t) => [t.categoryId, t])));
	const activity = $derived(view.data?.activity.entries ?? []);
	const nameOf = (id: string) => categories.find((c) => c.id === id)?.name ?? 'A category';

	let sheet = $state<'inspect' | 'category' | null>(null);
	let saving = $state(false);
	let chosenId = $state<string | null>(null);
	const failedId = $derived(failedForm && /^(assign|move|target):/.test(failedForm) ? failedForm.split(':')[1] : null);
	const inspectedId = $derived(chosenId ?? data.categoryId ?? failedId);
	const inspected = $derived(categories.find((c) => c.id === inspectedId) ?? null);
	const inspectedTarget = $derived(inspected ? (targets.get(inspected.id) ?? null) : null);
	const inspectedActivity = $derived(inspected ? activity.filter((e) => e.categoryId === inspected.id) : []);

	const tone = (available: number) => (available < 0 ? 'negative' : available > 0 ? 'positive' : 'zero');
	/** Share of the envelope still left: full when funded, draining as it's spent. Null when empty. */
	function leftShare(c: { activityMilliunits: number; availableMilliunits: number }) {
		if (c.availableMilliunits < 0) return 1;
		const total = Math.max(0, -c.activityMilliunits) + c.availableMilliunits;
		return total > 0 ? c.availableMilliunits / total : null;
	}
	const activityText = (value: number) =>
		value < 0 ? `${money(-value)} spent` : value > 0 ? `${money(value)} in` : 'No activity';
	const monthName = (month: string) =>
		new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' }).format(new Date(`${month}-01T00:00:00Z`));
	const weekday = (day: string | null) => (day ? day[0].toUpperCase() + day.slice(1) : '');

	/** A target in words, from its stored fields only. */
	function targetText(t: NonNullable<typeof inspectedTarget>) {
		const amount = t.amountMilliunits !== null ? money(t.amountMilliunits) : null;
		switch (t.kind) {
			case 'weekly':
				return `${amount} every ${weekday(t.weeklyWeekday)}`;
			case 'monthly':
				return `${amount} each month`;
			case 'yearly':
				return `${amount} by ${t.dueMonth ? monthName(t.dueMonth) : 'its month'}${t.repeatYears && t.repeatYears > 1 ? `, every ${t.repeatYears} years` : ', yearly'}`;
			case 'custom':
				return t.mode === 'balance-by-date'
					? `Have ${amount} by ${t.dueMonth ? monthName(t.dueMonth) : 'the date'}`
					: `${amount} a month until ${t.dueMonth ? monthName(t.dueMonth) : 'the date'}`;
			case 'credit-card-payment':
				return amount ? `Pay ${amount} toward the card each month` : 'Pay the card balance';
			case 'loan-payment':
				return `${amount} loan payment each month`;
			default:
				return targetKindText[t.kind] ?? t.kind;
		}
	}
	const snoozed = (t: NonNullable<typeof inspectedTarget>) => !!plan && t.snoozedMonths.includes(plan.month);

	function inspect(event: MouseEvent, id: string) {
		event.preventDefault();
		chosenId = id;
		sheet = 'inspect';
	}
	const inspectHref = (id: string) => `?month=${plan?.month ?? ''}&category=${encodeURIComponent(id)}#category-sheet`;

	const busy = (sending: boolean) => (saving = sending);
	const write = () => submitChange(busy, () => (sheet = null));
	const keep: SubmitFunction = () => {
		saving = true;
		return async ({ update }) => {
			await update({ reset: false, invalidateAll: false });
			saving = false;
		};
	};
	const reasonNote = (r: string | null) =>
		r === 'revision_changed' ? 'Your budget changed since you opened this. These figures are fresh now: check them and try again.' : null;
</script>

<svelte:head><title>Money · Personal Coach</title></svelte:head>

{#snippet hidden(name: string, month: string, key: string, rev: number | null)}
	<input type="hidden" name="month" value={month} />
	<input type="hidden" name="requestId" value={keyFor(form, name, key)} />
	{#if rev !== null}<input type="hidden" name="revision" value={rev} />{/if}
{/snippet}

{#snippet problem(name: string)}
	{#if failedForm === name && failure}
		<p class="error" role="alert">{reasonNote(reason) ?? failure}</p>
	{/if}
{/snippet}

{#snippet categoryRow(category: (typeof categories)[number])}
	{@const share = category.kind === 'spending' ? leftShare(category) : null}
	{@const target = targets.get(category.id)}
	<li>
		<a class="pc-row env" href={inspectHref(category.id)} onclick={(e) => inspect(e, category.id)}>
			<span class="env-top">
				<span class="pc-row__title">{category.name}</span>
				<span class="avail pc-num" data-tone={tone(category.availableMilliunits)}>{money(category.availableMilliunits)}</span>
			</span>
			{#if share !== null}
				<span class="pc-bar" aria-hidden="true"><i class:is-good={category.availableMilliunits >= 0} class:is-soon={category.availableMilliunits < 0} style:width="{share * 100}%"></i></span>
			{/if}
			<span class="pc-row__meta pc-num"
				>{activityText(category.activityMilliunits)}{category.assignedMilliunits ? ` of ${money(category.assignedMilliunits)} assigned` : ''}{target ? ` · target ${targetText(target)}` : ''}</span
			>
		</a>
	</li>
{/snippet}

<div class="page money">
	{#if view.gate}
		<MoneyGate gate={view.gate} />
	{:else if view.refused}
		<section class="pc-empty" aria-labelledby="refused-h">
			<h2 class="pc-empty__title" id="refused-h">Your budget refused this</h2>
			<p class="pc-empty__body">{view.refused.message}</p>
			<div class="pc-actions"><a class="pc-btn" href="/money">This month</a></div>
		</section>
	{:else if plan}
		<section class="pc-card hero" aria-labelledby="rta-h" data-tone={tone(plan.readyToAssignMilliunits)}>
			<div class="pc-card__head">
				<h2 class="pc-stat__label" id="rta-h">Ready to assign</h2>
				<nav class="month" aria-label="Budget month">
					<a class="pc-iconbtn" href={`?month=${shiftMonth(plan.month, -1)}`} data-sveltekit-noscroll aria-label="Previous month"><ChevronLeft size={18} aria-hidden="true" /></a>
					<span class="pc-footnote month-label">{plan.monthLabel}</span>
					<a class="pc-iconbtn" href={`?month=${shiftMonth(plan.month, 1)}`} data-sveltekit-noscroll aria-label="Next month"><ChevronRight size={18} aria-hidden="true" /></a>
				</nav>
			</div>
			<p class="pc-stat-xl rta pc-num">{money(plan.readyToAssignMilliunits)}</p>
			{#if plan.readyToAssignMilliunits < 0}
				<p class="rta-note">Over-assigned by {money(-plan.readyToAssignMilliunits)}. Lower an envelope.</p>
			{:else if plan.readyToAssignMilliunits === 0 && plan.assignedMilliunits > 0}
				<p class="rta-note quiet">All money assigned.</p>
			{/if}
			<dl class="pc-triad">
				<div><dd class="pc-num">{money(plan.assignedMilliunits)}</dd><dt>Assigned</dt></div>
				<div><dd class="pc-num">{money(-plan.activityMilliunits)}</dd><dt>{plan.activityMilliunits <= 0 ? 'Spent' : 'Net in'}</dt></div>
				<div><dd class="pc-num">{money(plan.availableMilliunits)}</dd><dt>Available</dt></div>
			</dl>
			<p class="pc-row__meta asof">{view.summary.budgetName}{view.fetchedAt ? ` · as of ${ago(view.fetchedAt)}` : ''}{plan.month !== plan.currentMonth ? ` · not the current month` : ''}</p>
		</section>

		<SyncStrip counts={view.summary.outbox} />

		<div class="pc-cols"><div>
		{#if overspent.length}
			<section class="over" aria-label="Overspent">
				<ul class="pc-card is-flush pc-list">
					{#each overspent as category (category.id)}
						<li>
							<a class="pc-row overspent" href={inspectHref(category.id)} onclick={(e) => inspect(e, category.id)}>
								<span class="pc-dot pc-dot--soon" aria-hidden="true"></span>
								<span class="pc-row__title">{category.name} is overspent</span>
								<span class="pc-num">{canWrite ? 'Cover ' : ''}{money(-category.availableMilliunits)}</span>
								<ChevronRight size={16} aria-hidden="true" />
							</a>
						</li>
					{/each}
				</ul>
			</section>
		{/if}

		{#if canWrite}
			<section aria-labelledby="auto-h">
				<div class="pc-sh"><h2 class="pc-sh__title" id="auto-h">Auto-assign</h2><span class="pc-sh__meta">preview first</span></div>
				<div class="pc-card auto">
					<form class="auto-pick" method="POST" action="?/preview" use:enhance={keep}>
						<input type="hidden" name="month" value={plan.month} />
						<label class="pc-field">
							<span>Assign by</span>
							<select name="strategy">
								{#each Object.entries(strategyText) as [value, label] (value)}
									<option {value} selected={preview?.strategy === value}>{label}</option>
								{/each}
							</select>
						</label>
						<button class="pc-btn" disabled={saving}><Sparkles size={16} aria-hidden="true" />Preview</button>
					</form>
					{#if preview}
						{#if preview.moves.length}
							<ul class="pc-list moves" aria-label="Auto-assign preview">
								{#each preview.moves as move (move.categoryId)}
									<li class="pc-row"><span class="pc-row__title">{nameOf(move.categoryId)}</span><span class="pc-row__trail pc-num">{money(move.amountMilliunits, true)}</span></li>
								{/each}
							</ul>
							<p class="pc-row__meta">{money(preview.totalAssignedMilliunits, true)} in total · Ready to assign after: {money(preview.readyToAssignAfterMilliunits)}</p>
							<form method="POST" action="?/autoAssign" data-form="auto" use:enhance={write()}>
								{@render hidden('auto', plan.month, data.requestIds.auto, previewRevision)}
								<input type="hidden" name="strategy" value={preview.strategy} />
								<button class="pc-btn pc-btn--primary" disabled={saving}>Assign these</button>
							</form>
						{:else}
							<p class="pc-row__meta">{strategyText[preview.strategy] ?? preview.strategy}: nothing to assign this month.</p>
						{/if}
					{/if}
					{@render problem('auto')}
				</div>
			</section>
		{/if}

		{#each groups as group (group.id)}
			<section aria-label={group.name}>
				<div class="pc-sh">
					<h2 class="pc-sh__title">{group.name}</h2>
					<span class="pc-sh__meta pc-num">{money(group.categories.reduce((sum, c) => sum + c.availableMilliunits, 0))} left</span>
				</div>
				<ul class="pc-card is-flush pc-list">
					{#each group.categories as category (category.id)}
						{@render categoryRow(category)}
					{/each}
				</ul>
			</section>
		{:else}
			<p class="pc-section-note">This budget has no categories yet.</p>
		{/each}

		{#if canWrite}
			<div class="pc-actions add">
				<a class="pc-btn" href="#add-category" onclick={(e) => { e.preventDefault(); sheet = 'category'; }}><Plus size={16} aria-hidden="true" />Add category or group</a>
			</div>
		{/if}

		</div><div>
		{#if view.summary.groceryCategoryIds.length}
			<a class="pc-card grocery" href="/money/groceries">
				<ShoppingBasket size={18} aria-hidden="true" />
				<span>Log grocery prices <span class="pc-row__meta">from your grocery transactions</span></span>
				<ChevronRight size={16} aria-hidden="true" />
			</a>
		{/if}
		{@render cashEntry()}
		</div></div>
	{/if}

	{#if !plan}
		<div class="pc-cols"><div>{@render cashEntry()}</div><div class="waiting">{#if view.gate}<SyncStrip counts={view.summary.outbox} />{/if}</div></div>
	{/if}
</div>

{#snippet cashEntry()}
	<section aria-labelledby="add-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="add-h">Add a cash entry</h2><span class="pc-sh__meta">kept here until it has details</span></div>
		<form class="pc-card expense" method="POST" action="?/expense" data-form="expense" data-clear use:enhance={submitChange(busy)}>
			<input type="hidden" name="requestId" value={keyFor(form, 'expense', data.requestIds.expense)} />
			<div class="pc-fields">
				<label class="pc-field">
					<span>Amount ($)</span>
					<input class="pc-num" id="cash-amount" name="amount" inputmode="decimal" placeholder="0.00" autocomplete="off" required defaultValue={expenseDraft?.amount ?? ''} />
				</label>
				<label class="pc-field">
					<span>What</span>
					<input name="what" maxlength="120" placeholder="Coffee" autocomplete="off" defaultValue={expenseDraft?.what ?? ''} />
				</label>
				<label class="pc-field">
					<span>Spent on</span>
					<input name="spentOn" type="date" max={data.today} defaultValue={expenseDraft?.spentOn || data.today} />
				</label>
			</div>
			{@render problem('expense')}
			<button class="pc-btn pc-btn--lg" class:pc-btn--primary={!view.gate} disabled={saving}>{saving ? 'Saving…' : 'Save cash entry'}</button>
			<p class="pc-row__meta">It isn't in your budget or any balance until you pick its account, payee and category.</p>
		</form>
	</section>
{/snippet}

{#if plan}
	<Sheet
		id="category-sheet"
		title={inspected?.name ?? 'Category'}
		bind:open={() => sheet === 'inspect', (v) => (sheet = v ? 'inspect' : null)}
		initiallyOpen={!!inspected && (!!data.categoryId || !!failedId)}
	>
		{#if inspected}
			{@const target = inspectedTarget}
			<div class="inspect" data-tone={tone(inspected.availableMilliunits)}>
				<p class="inspect-value pc-num">{money(inspected.availableMilliunits)}</p>
				<p class="inspect-label">Available in {plan.monthLabel}</p>
			</div>
			<dl class="facts pc-card is-flush">
				<div><dt>Assigned</dt><dd class="pc-num">{money(inspected.assignedMilliunits)}</dd></div>
				<div><dt>Activity</dt><dd class="pc-num">{activityText(inspected.activityMilliunits)}</dd></div>
				<div><dt>Target</dt><dd>{target ? targetText(target) : 'None'}{target && snoozed(target) ? ' · snoozed' : ''}</dd></div>
			</dl>

			{#if inspectedActivity.length}
				<ul class="pc-card is-flush pc-list recent" aria-label="Recent activity">
					{#each inspectedActivity as entry (entry.transactionId)}
						<li class="pc-row"><span class="pc-row__body"><span class="pc-row__title">{entry.payee}</span><span class="pc-row__meta">{dayLabel(entry.date)}{entry.fromSplit ? ' · split' : ''}</span></span><span class="pc-row__trail pc-num">{money(entry.amountMilliunits)}</span></li>
					{/each}
				</ul>
			{/if}

			{#if canWrite && inspected.availableMilliunits < 0}
				{@const id = inspected.id}
				{#if sources.length}
					<form class="sheet-form cover" method="POST" action="?/move" data-form={`move:${id}`} use:enhance={write()}>
						{@render hidden(`move:${id}`, plan.month, data.requestIds.move, revision)}
						<input type="hidden" name="shown" value={id} />
						<input type="hidden" name="to" value={id} />
						<label class="pc-field">
							<span>Cover from</span>
							<select name="from" required>
								{#each sources as source (source.id)}<option value={source.id}>{source.name} · {money(source.left)}</option>{/each}
							</select>
						</label>
						<label class="pc-field">
							<span>Amount</span>
							<span class="pc-field__affix" aria-hidden="true">$</span>
							<input class="pc-num" name="amount" inputmode="decimal" autocomplete="off" required value={amountInput(-inspected.availableMilliunits)} />
						</label>
						{@render problem(`move:${id}`)}
						<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>{saving ? 'Saving…' : 'Cover it'}</button>
					</form>
				{:else}
					<p class="pc-callout cover">Nothing has money left to cover this in {plan.monthLabel}.</p>
				{/if}
			{/if}
			{#if canWrite}
				<form class="sheet-form" method="POST" action="?/assign" data-form={`assign:${inspected.id}`} use:enhance={write()}>
					{@render hidden(`assign:${inspected.id}`, plan.month, data.requestIds.assign, revision)}
					<input type="hidden" name="categoryId" value={inspected.id} />
					<input type="hidden" name="previousAssigned" value={inspected.assignedMilliunits} />
					<label class="pc-field">
						<span>Assigned in {plan.monthLabel}</span>
						<span class="pc-field__affix" aria-hidden="true">$</span>
						<input class="pc-num" name="assigned" inputmode="decimal" autocomplete="off" value={amountInput(inspected.assignedMilliunits)} onfocus={(e) => e.currentTarget.select()} />
					</label>
					{@render problem(`assign:${inspected.id}`)}
					<button class="pc-btn pc-btn--lg" class:pc-btn--primary={inspected.availableMilliunits >= 0} disabled={saving}>{saving ? 'Saving…' : 'Assign'}</button>
				</form>

				{#if inspected.availableMilliunits >= 0}
				<details class="more" open={failedForm === `move:${inspected.id}`}>
					<summary>Move money</summary>
					<form class="sheet-form" method="POST" action="?/move" data-form={`move:${inspected.id}`} use:enhance={write()}>
						{@render hidden(`move:${inspected.id}`, plan.month, data.requestIds.move, revision)}
						<input type="hidden" name="from" value={inspected.id} />
						<label class="pc-field">
							<span>Amount</span>
							<span class="pc-field__affix" aria-hidden="true">$</span>
							<input class="pc-num" name="amount" inputmode="decimal" autocomplete="off" placeholder="0.00" required />
						</label>
						<label class="pc-field">
							<span>To</span>
							<select name="to" required>
								<option value="rta">Ready to assign</option>
								{#each groups as group (group.id)}
									<optgroup label={group.name}>
										{#each group.categories.filter((c) => c.id !== inspected.id) as c (c.id)}<option value={c.id}>{c.name}</option>{/each}
									</optgroup>
								{/each}
							</select>
						</label>
						{@render problem(`move:${inspected.id}`)}
						<button class="pc-btn" disabled={saving}>Move</button>
					</form>
				</details>
				{/if}

				<details class="more" open={failedForm === `target:${inspected.id}`}>
					<summary>{target ? 'Change target' : 'Set a target'}</summary>
					<form class="sheet-form target-form" method="POST" action="?/target" data-form={`target:${inspected.id}`} use:enhance={write()}>
						{@render hidden(`target:${inspected.id}`, plan.month, data.requestIds.target, revision)}
						<input type="hidden" name="categoryId" value={inspected.id} />
						<label class="pc-field">
							<span>Kind</span>
							<select name="kind">
								{#each Object.entries(targetKindText) as [value, label] (value)}
									<option {value} selected={(target?.kind ?? 'monthly') === value}>{label}</option>
								{/each}
							</select>
						</label>
						<label class="pc-field">
							<span>Amount</span>
							<span class="pc-field__affix" aria-hidden="true">$</span>
							<input class="pc-num" name="amount" inputmode="decimal" autocomplete="off" value={target?.amountMilliunits ? amountInput(target.amountMilliunits) : ''} placeholder="0.00" />
						</label>
						<label class="pc-field when-weekly">
							<span>Day (weekly)</span>
							<select name="weekday">
								{#each ['monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday'] as day (day)}<option value={day} selected={target?.weeklyWeekday === day}>{weekday(day)}</option>{/each}
							</select>
						</label>
						<label class="pc-field when-dated">
							<span>Due month (yearly, custom)</span>
							<input name="dueMonth" type="month" value={target?.dueMonth ?? ''} />
						</label>
						<label class="pc-field when-custom">
							<span>Custom</span>
							<select name="mode">
								<option value="monthly-until" selected={target?.mode !== 'balance-by-date'}>Amount each month until</option>
								<option value="balance-by-date" selected={target?.mode === 'balance-by-date'}>Have the amount by</option>
							</select>
						</label>
						{@render problem(`target:${inspected.id}`)}
						<button class="pc-btn" disabled={saving}>Save target</button>
					</form>
					{#if target}
						<div class="pc-actions pc-asks">
							{#if !snoozed(target)}
								<details name="target-ask">
								<summary class="pc-btn pc-btn--sm">Snooze this month</summary>
								<form method="POST" action="?/snooze" data-form={`target:${inspected.id}`} use:enhance={write()}>
									{@render hidden(`target:${inspected.id}`, plan.month, data.requestIds.snooze, revision)}
									<input type="hidden" name="targetId" value={target.targetId} />
									<input type="hidden" name="categoryId" value={inspected.id} />
									<p class="pc-row__meta">It won't ask for money in {plan.monthLabel}. It can't be taken back from here.</p>
									<button class="pc-btn pc-btn--sm pc-btn--primary" disabled={saving}>Snooze it</button>
								</form>
							</details>
							{/if}
							<details name="target-ask">
								<summary class="pc-btn pc-btn--sm">Remove target</summary>
								<form method="POST" action="?/endTarget" data-form={`target:${inspected.id}`} use:enhance={write()}>
									{@render hidden(`target:${inspected.id}`, plan.month, data.requestIds.end, revision)}
									<input type="hidden" name="targetId" value={target.targetId} />
									<input type="hidden" name="categoryId" value={inspected.id} />
									<p class="pc-row__meta">{targetText(target)} goes. To have it again, set it again.</p>
									<button class="pc-btn pc-btn--sm pc-btn--primary" disabled={saving}>Remove it</button>
								</form>
							</details>
						</div>
					{/if}
				</details>
				<a class="pc-btn pc-btn--plain" href={`/money/accounts?category=${encodeURIComponent(inspected.id)}`}>Transactions in {inspected.name}</a>
			{:else}
				<p class="pc-row__meta">Your connection can read this budget but not change it.</p>
			{/if}
		{/if}
	</Sheet>

	<Sheet id="add-category" title="Add category" bind:open={() => sheet === 'category', (v) => (sheet = v ? 'category' : null)} initiallyOpen={failedForm === 'category' || failedForm === 'group'}>
		<form class="sheet-form" method="POST" action="?/addCategory" data-form="category" data-clear use:enhance={write()}>
			{@render hidden('category', plan.month, data.requestIds.category, revision)}
			<label class="pc-field">
				<span>Name</span>
				<!-- svelte-ignore a11y_autofocus (the sheet was opened to write this) -->
				<input name="name" autofocus required maxlength="80" placeholder="Groceries" autocomplete="off" />
			</label>
			<label class="pc-field">
				<span>Group</span>
				<select name="groupId" required>
					{#each plan.groups as group (group.id)}<option value={group.id}>{group.name}</option>{/each}
				</select>
			</label>
			{@render problem('category')}
			<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={saving}>Add category</button>
		</form>
		<form class="sheet-form group-form" method="POST" action="?/addGroup" data-form="group" data-clear use:enhance={write()}>
			{@render hidden('group', plan.month, data.requestIds.group, revision)}
			<label class="pc-field">
				<span>New group</span>
				<input name="name" required maxlength="80" placeholder="Everyday" autocomplete="off" />
			</label>
			{@render problem('group')}
			<button class="pc-btn" disabled={saving}>Add group</button>
		</form>
	</Sheet>
{/if}

<style>
	.money > section + section,
	.money > section {
		margin-top: var(--space-4);
	}
	.money > section:first-child {
		margin-top: 0;
	}
	.expense {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.hero .pc-card__head {
		align-items: center;
	}
	.month {
		display: flex;
		align-items: center;
		margin: -8px -8px -8px 0;
	}
	.month .pc-iconbtn {
		width: 36px;
		height: 36px;
	}
	.month-label {
		min-width: 6.5rem;
		color: var(--ink-2);
		text-align: center;
	}
	.rta {
		margin-top: 2px;
	}
	.hero[data-tone='negative'] .rta,
	.rta-note {
		color: var(--danger);
	}
	.rta-note {
		margin-top: var(--space-1);
		font-size: 13px;
		font-weight: 600;
	}
	.rta-note.quiet {
		color: var(--ink-3);
	}
	.hero .pc-triad {
		margin: var(--space-3) calc(var(--space-2) * -1) var(--space-2);
	}
	.hero .pc-triad > div {
		display: flex;
		flex-direction: column-reverse;
		justify-content: flex-end;
	}
	.hero dd {
		margin: 0;
		font-size: 16px;
		font-weight: 700;
	}
	.hero dt {
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 600;
	}
	.asof {
		overflow-wrap: anywhere;
	}
	.overspent,
	.grocery {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-top: var(--space-3);
		text-decoration: none;
		font-weight: 650;
	}
	.overspent {
		margin-top: 0;
		color: var(--danger);
	}
	.over {
		margin-top: var(--space-3);
	}
	.overspent .pc-row__title {
		flex: 1;
		min-width: 0;
		color: inherit;
		overflow-wrap: anywhere;
	}
	.cover {
		margin-block: var(--space-4);
	}
	.grocery {
		color: var(--ink);
	}
	.overspent :global(svg:last-child),
	.grocery :global(svg:last-child) {
		margin-inline-start: auto;
	}
	.auto {
		display: grid;
		gap: var(--space-3);
	}
	.auto-pick {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.auto-pick .pc-field {
		flex: 1 1 18rem;
		min-width: 0;
	}
	.moves .pc-row {
		min-height: 40px;
		justify-content: space-between;
	}
	.env {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 6px;
		min-height: 0;
	}
	.env-top {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.avail {
		flex: none;
		font-size: 16px;
		font-weight: 700;
	}
	.avail[data-tone='negative'] {
		color: var(--accent);
	}
	.avail[data-tone='zero'] {
		color: var(--ink-3);
	}
	.add {
		margin-top: var(--space-3);
	}
	.inspect {
		display: grid;
		justify-items: center;
		gap: 2px;
		padding-block: var(--space-2);
	}
	.inspect-value {
		font-size: 40px;
		font-weight: 700;
		letter-spacing: -0.03em;
		line-height: 44px;
	}
	.inspect[data-tone='negative'] .inspect-value {
		color: var(--danger);
	}
	.inspect-label {
		color: var(--ink-3);
		font-size: 12px;
		font-weight: 600;
	}
	.facts,
	.recent {
		margin: var(--space-3) 0;
	}
	.facts div {
		display: flex;
		justify-content: space-between;
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
	}
	.facts dt {
		color: var(--ink-2);
	}
	.facts dd {
		margin: 0;
		font-weight: 700;
		text-align: end;
	}
	.sheet-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.group-form {
		margin-top: var(--space-5);
	}
	.more {
		margin-top: var(--space-4);
	}
	.more > summary {
		min-height: var(--tap);
		display: flex;
		align-items: center;
		font-weight: 650;
		color: var(--done);
		cursor: pointer;
	}
	.more .pc-actions {
		margin-top: var(--space-3);
	}
	/* Only the fields the chosen kind uses; CSS reads the choice, so it works without JavaScript. */
	.target-form .when-weekly,
	.target-form .when-dated,
	.target-form .when-custom {
		display: none;
	}
	.target-form:has(option[value='weekly']:checked) .when-weekly,
	.target-form:has(option[value='yearly']:checked) .when-dated,
	.target-form:has(option[value='custom']:checked) .when-dated,
	.target-form:has(option[value='custom']:checked) .when-custom {
		display: grid;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
</style>
