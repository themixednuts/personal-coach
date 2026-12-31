<script lang="ts">
	import { enhance, type ActionResult, type SubmitFunction } from '$app/forms';
	import { page } from '$app/state';
	import { finishStep, refreshCareer, type DueStep } from '#lib/career/finish.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import { Briefcase, Check, ChevronDown, ChevronLeft, ChevronRight, ExternalLink, Pencil, Plus } from '@lucide/svelte';
	import { dayLabel, monthDay, plusDays, weekdayName } from '#lib/dates.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet, isOpen } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import { useWebMcp } from '#lib/webmcp/use.svelte.js';
	import { keepTyping } from '#lib/ui/typing.js';
	import type { PageProps } from './$types.js';

	/**
	 * Career (StCareer): the next steps across leads (Done or move to tomorrow), the leads, and the
	 * proof still to build. A lead opens its detail (`?lead=`; the right pane on wide screens).
	 * TODO(server): evidence can't be marked built, so Proof to build has no Mark built.
	 */
	let { data, form }: PageProps = $props();
	const summary = $derived(data.summary);
	// WebMCP: log activity on the lead that's open.
	useWebMcp(
		() => ['add_career_log'],
		() => (data.leadId ? { leadId: data.leadId } : {})
	);
	type SummaryLead = (typeof summary.stages)[number]['leads'][number];

	const stageLabel = $derived(Object.fromEntries(summary.stages.map((s) => [s.stage, s.label])));
	const all = $derived(summary.stages.flatMap((s) => s.leads));
	const active = $derived(all.filter((l) => l.stage !== 'closed'));
	// Soonest next step first; leads without one go last.
	const byDue = (a: SummaryLead, b: SummaryLead) =>
		(a.dueInDays ?? 9999) - (b.dueInDays ?? 9999) || (a.nextStep?.time ?? '99').localeCompare(b.nextStep?.time ?? '99');
	const dueSoon = $derived(active.filter((l) => l.dueInDays !== null && l.dueInDays <= 7));
	const shown = $derived(
		(data.filter === 'all'
			? active
			: data.filter === 'due'
				? dueSoon
				: all.filter((l) => l.stage === data.filter)
		).toSorted(byDue)
	);

	// Wide screens open the first lead when none is chosen; phones show the list.
	const selected = $derived(all.find((l) => l.id === data.leadId) ?? shown[0] ?? null);
	const hasLead = $derived(!!data.leadId && all.some((l) => l.id === data.leadId));

	const filters = $derived([
		{ id: 'due', label: 'Due soon', count: dueSoon.length },
		{ id: 'all', label: 'All', count: active.length },
		...summary.stages
			.filter((s) => s.count > 0 || data.filter === s.stage)
			.map((s) => ({ id: s.stage, label: s.label, count: s.count }))
	]);
	const filterHref = (id: string) => (id === 'all' ? '/career' : `/career?stage=${id}`);
	const leadHref = (id: string) =>
		`/career?${data.filter === 'all' ? '' : `stage=${data.filter}&`}lead=${encodeURIComponent(id)}`;

	/** Of the evening the owner is still in: after midnight that is yesterday, and not overdue yet. */
	const thisEvening = (lead: SummaryLead) => summary.evening !== null && lead.nextStep?.dueOn === summary.evening;
	function dueLabel(lead: SummaryLead) {
		const step = lead.nextStep;
		if (!step?.dueOn || lead.dueInDays === null) return null;
		if (thisEvening(lead)) return `Yesterday${step.time ? ` ${step.time}` : ''}`;
		const day =
			lead.dueInDays < 0
				? `${-lead.dueInDays}d overdue`
				: lead.dueInDays === 0
					? 'Today'
					: lead.dueInDays === 1
						? 'Tomorrow'
						: dayLabel(step.dueOn);
		return step.time && lead.dueInDays >= 0 ? `${day} ${step.time}` : day;
	}
	const dueTone = (days: number | null) =>
		days === null ? undefined : days < 0 ? 'danger' : days === 0 ? 'accent' : days <= 2 ? 'warn' : undefined;

	const strengthMeta = {
		strong: { label: 'Direct', tone: 'pc-pill--good' },
		partial: { label: 'Partial', tone: 'pc-pill--done' },
		gap: { label: 'Gap', tone: 'pc-pill--soon' }
	} as const;

	// ---- Actions ----
	let busy = $state(false);
	const samples = $derived(all.filter((l) => l.sample).length);
	$effect(() => {
		if (isOpen('next-step')) nextProblem = null;
	});
	/** What a save in the Next step sheet was refused for, shown where it was typed. */
	let nextProblem = $state<string | null>(null);
	/** Without JavaScript, a refused post comes back with the page. */
	const failure = $derived(form && 'message' in form && !('create' in form) ? form.message : null);
	const setBusy = (is: boolean) => (busy = is);

	type Undo = () => Promise<ActionResult>;
	/** Runs one change, shows the result and offers it back when it can be taken back. */
	const act =
		(done: string, undo?: Undo): SubmitFunction =>
		({ formElement }) => {
			busy = true;
			return async ({ result }) => {
				try {
					const fresh = await refreshCareer();
					if (result.type === 'success') {
						formElement.reset();
						await closeSheet();
						showToast(done, undo && { label: 'Undo', run: () => takeBack(undo), back: () => document.getElementById('steps-h') });
						return;
					}
					const said = problemText(result, fresh, "Couldn't save. Try again.");
					if (isOpen('next-step')) nextProblem = said;
					else showToast(said);
				} finally {
					busy = false;
				}
			};
		};
	async function takeBack(undo: Undo) {
		const result = await undo();
		const fresh = await refreshCareer();
		if (result.type !== 'success') showToast(problemText(result, fresh, "Couldn't undo that."));
	}
	// Undo goes against the version the change made, which the refresh has brought by then.
	const versionOf = (id: string) => all.find((l) => l.id === id)?.version ?? 0;
	const backToDay = (lead: SummaryLead): Undo => {
		const step = lead.nextStep;
		return () =>
			postAction('/career?/next', {
				id: lead.id,
				version: versionOf(lead.id),
				text: step?.text ?? '',
				dueOn: step?.dueOn ?? '',
				time: step?.time ?? ''
			});
	};
	const backToStage = (lead: SummaryLead): Undo => {
		const { id, stage } = lead;
		return () => postAction('/career?/stage', { id, version: versionOf(id), stage });
	};
	const dueStep = (lead: SummaryLead): DueStep => ({
		leadId: lead.id,
		dueOn: lead.nextStep?.dueOn ?? data.today,
		time: lead.nextStep?.time ?? null
	});

	// Success redirects to the new lead; a rejected form stays open with its message.
	const create: SubmitFunction = ({ formData }) => {
		busy = true;
		const company = String(formData.get('company') ?? '').trim();
		return async ({ result, update }) => {
			try {
				if (result.type === 'redirect') {
					await closeSheet();
					showToast(`Added ${company}.`);
				}
				await update();
			} finally {
				busy = false;
			}
		};
	};

	// Steps across active leads, soonest first.
	const steps = $derived(active.filter((l) => l.nextStep).toSorted(byDue));
	// A long list would push the leads out of reach, so it opens on its own.
	const fewSteps = 8;
	const allSteps = $derived(steps.length <= fewSteps + 2 || page.url.searchParams.has('steps'));
	const listed = $derived(allSteps ? steps : steps.slice(0, fewSteps));
	const proofs = $derived(
		active.flatMap((l) => l.evidence.filter((e) => e.strength !== 'strong').map((e) => ({ ...e, lead: l })))
	);
	/**
	 * One day on from when it is due. After midnight "tomorrow" could be either day, so the button
	 * names it then.
	 */
	function nextDay(lead: SummaryLead) {
		const day = thisEvening(lead) ? data.today : plusDays(data.today, 1);
		return summary.evening === null
			? { day, label: 'Tomorrow', moved: 'Moved to tomorrow.' }
			: { day, label: weekdayName(day), moved: `Moved to ${dayLabel(day)}.` };
	}
	const initial = (text: string) => (text.trim()[0] ?? '·').toUpperCase();
	const stageTone = (stage: string) => (stage === 'interview' || stage === 'offer' ? 'pc-pill--soon' : stage === 'closed' ? '' : 'pc-pill--done');
</script>

<svelte:head><title>{hasLead && selected ? `${selected.company} · Career` : 'Career · Personal Coach'}</title></svelte:head>

<div class="page career" data-has-lead={hasLead}>
	<div class="split">
		<div class="pipeline">
			{#if data.deleted}
				<form class="pc-card undo-row" method="POST" action="?/restore" role="status">
					<span>Lead deleted.</span>
					<input type="hidden" name="id" value={data.deleted} />
					<!-- The page it was deleted from is gone: the way back is where you go on. -->
					<button class="pc-btn pc-btn--sm" {@attach (button) => button.focus({ preventScroll: true })}>Undo</button>
				</form>
			{/if}

			<section aria-labelledby="steps-h">
				<div class="pc-sh first">
					<h2 class="pc-sh__title" id="steps-h" tabindex="-1">Next steps</h2>
					<span class="pc-sh__meta">{summary.counts.active} open · {summary.counts.dueToday} today</span>
				</div>
				{#if steps.length}
					<ul class="pc-card is-flush pc-list">
						{#each listed as lead (lead.id)}
							{@const due = dueLabel(lead)}
							{@const next = nextDay(lead)}
							<li class="step">
								<p class="step-top">
									{#if due}<span class="pc-pill" class:pc-pill--soon={(lead.dueInDays ?? 9) <= 0}>{due}</span>{/if}
									<a class="pc-caption co" href={leadHref(lead.id)} data-sveltekit-noscroll>{lead.company}</a>
								</p>
								<p class="step-text">{lead.nextStep?.text}</p>
								<div class="pc-actions">
									<form method="POST" action="?/done" use:enhance={finishStep(dueStep(lead), setBusy)}>
										<input type="hidden" name="id" value={lead.id} />
										<input type="hidden" name="version" value={lead.version} />
										<input type="hidden" name="text" value={lead.nextStep?.text ?? ''} />
										<input type="hidden" name="requestId" value={data.requestId} />
										<button class="pc-btn pc-btn--sm pc-btn--primary" disabled={busy}>Done</button>
									</form>
									<form method="POST" action="?/next" use:enhance={act(next.moved, backToDay(lead))}>
										<input type="hidden" name="id" value={lead.id} />
										<input type="hidden" name="version" value={lead.version} />
										<input type="hidden" name="text" value={lead.nextStep?.text ?? ''} />
										<input type="hidden" name="dueOn" value={next.day} />
										<input type="hidden" name="time" value={lead.nextStep?.time ?? ''} />
										<button class="pc-btn pc-btn--sm" disabled={busy}>{next.label}</button>
									</form>
								</div>
								{#if failure && form && 'id' in form && form.id === lead.id}<p class="pc-error" role="alert">{failure}</p>{/if}
							</li>
						{/each}
						{#if !allSteps}
							<li><a class="pc-row more" href="/career?steps=all" data-sveltekit-noscroll data-sveltekit-replacestate>Show all {steps.length} next steps</a></li>
						{/if}
					</ul>
				{:else}
					<div class="pc-empty">
						<span class="pc-empty__icon"><Briefcase size={24} aria-hidden="true" /></span>
						<p class="pc-empty__title">{active.length ? 'No next steps set' : 'No leads yet'}</p>
						<p class="pc-empty__body">{active.length ? 'Open a lead and set what comes next.' : 'Add a company and role, and the step you will take.'}</p>
						<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="#add-lead">Add lead</a></div>
					</div>
				{/if}
			</section>

			<section aria-labelledby="leads-h">
				<div class="pc-sh">
					<h2 class="pc-sh__title" id="leads-h">Leads</h2>
					<a class="pc-sh__link" href="#add-lead"><Plus size={16} aria-hidden="true" />Add lead</a>
				</div>
				<nav class="pc-chips is-scroll filters" aria-label="Filter leads">
					{#each filters as f (f.id)}
						<a class="pc-chip" href={filterHref(f.id)} aria-current={data.filter === f.id ? 'true' : undefined} data-sveltekit-replacestate data-sveltekit-noscroll>
							{f.label} <span class="pc-num">{f.count}</span>
						</a>
					{/each}
				</nav>
				{#if shown.length}
					<ul class="pc-shelf leads">
						{#each shown as lead (lead.id)}
							<li>
								<a
									class="pc-card lead"
									href={leadHref(lead.id)}
									aria-current={hasLead && lead.id === selected?.id ? 'true' : undefined}
									data-sveltekit-noscroll
									data-sveltekit-replacestate
								>
									<span class="pc-circle avatar" aria-hidden="true">{initial(lead.company)}</span>
									<span class="pc-headline name">{lead.company}</span>
									<span class="pc-row__sub role">{lead.role}{lead.location ? ` · ${lead.location}` : ''}</span>
									<span class="pc-pill {stageTone(lead.stage)}">{stageLabel[lead.stage]}</span>
								</a>
							</li>
						{/each}
					</ul>
				{:else}
					<p class="pc-section-note">{data.filter === 'due' ? 'Nothing due this week.' : data.filter === 'all' ? 'No active leads.' : `No ${stageLabel[data.filter]?.toLowerCase() ?? ''} leads.`}</p>
				{/if}
			</section>

			{#if proofs.length}
				<section aria-labelledby="proof-h">
					<div class="pc-sh"><h2 class="pc-sh__title" id="proof-h">Proof to build</h2><span class="pc-sh__meta">{proofs.length}</span></div>
					<ul class="pc-card is-flush pc-list">
						{#each proofs as p, i (`${p.lead.id}${p.need}${i}`)}
							<li class="pc-row proof-row">
								<span class="pc-row__body">
									<span class="proof-top"><span class="pc-row__title">{p.need}</span><span class="pc-pill {strengthMeta[p.strength].tone}">{strengthMeta[p.strength].label}</span></span>
									<span class="pc-row__sub">{p.proof}</span>
									<span class="pc-row__meta">For {p.lead.company}{#if p.guideUrl} · <a href={p.guideUrl} rel="noreferrer">Guide</a>{/if}</span>
								</span>
							</li>
						{/each}
					</ul>
				</section>
			{/if}

			{#if summary.sample}
				<div class="clear">
					<p class="pc-section-note">These leads are sample data.</p>
					<a class="pc-btn pc-btn--plain pc-btn--sm" href="#clear-samples">Clear sample leads</a>
				</div>
			{/if}
		</div>

		{#if selected}
			{@const lead = selected}
			{@const due = dueLabel(lead)}
			<article class="detail" aria-labelledby="detail-h">
				<a class="pc-back back" href={data.filter === 'all' ? '/career' : `/career?stage=${data.filter}`} data-sveltekit-noscroll>
					<ChevronLeft size={22} aria-hidden="true" />Career
				</a>
				<header class="detail-head">
					<h2 class="pc-title" id="detail-h">{lead.company}</h2>
					<p class="role">{lead.role}{lead.location ? ` · ${lead.location}` : ''}{lead.comp ? ` · ${lead.comp}` : ''}</p>
				</header>

				<a class="pc-chip stage-change" href="#stage-picker" aria-label="Stage: {stageLabel[lead.stage]}. Change stage">
					{stageLabel[lead.stage]}
					<ChevronDown size={16} aria-hidden="true" />
				</a>

				<section class="pc-card next" aria-labelledby="next-h">
					<div class="next-top">
						<h3 class="pc-caption" id="next-h">Next step</h3>
						{#if due}<span class="pc-pill" class:pc-pill--soon={(lead.dueInDays ?? 9) <= 0}>{due}</span>{/if}
					</div>
					{#if lead.nextStep}
						<p class="next-text">{lead.nextStep.text}</p>
						{#if lead.nextStep.written}<p class="pc-section-note">{lead.nextStep.written}</p>{/if}
						<div class="next-actions">
							<form method="POST" action="?/done" use:enhance={finishStep(dueStep(lead), setBusy)}>
								<input type="hidden" name="id" value={lead.id} />
								<input type="hidden" name="version" value={lead.version} />
								<input type="hidden" name="text" value={lead.nextStep.text} />
								<input type="hidden" name="requestId" value={data.requestId} />
								<button class="pc-btn pc-btn--primary" disabled={busy}><Check size={16} strokeWidth={2.5} aria-hidden="true" /> Done</button>
							</form>
							<a class="pc-btn" href="#next-step"><Pencil size={15} aria-hidden="true" /> Change</a>
						</div>
					{:else}
						<p class="next-text muted">None set.</p>
						<div class="next-actions">
							<a class="pc-btn pc-btn--primary" href="#next-step">Set next step</a>
						</div>
					{/if}
					{#if failure && form && 'id' in form && form.id === lead.id}<p class="pc-error" role="alert">{failure}</p>{/if}
				</section>

				{#if lead.contact?.name || lead.fit}
					<section aria-labelledby="contact-h">
						<div class="pc-sh"><h3 class="pc-sh__title" id="contact-h">Contact</h3></div>
						<div class="pc-card block">
							{#if lead.contact?.name}
								<p><strong>{lead.contact.name}</strong>{#if lead.contact.title}<span class="muted">{` · ${lead.contact.title}`}</span>{/if}</p>
							{/if}
							{#if lead.fit}<p class="fit">{lead.fit}</p>{/if}
						</div>
					</section>
				{/if}

				{#if lead.evidence.length}
					<section aria-labelledby="ev-h">
						<div class="pc-sh"><h3 class="pc-sh__title" id="ev-h">Evidence</h3></div>
						<ul class="pc-card is-flush pc-list evidence">
							{#each lead.evidence as item (item.need)}
								<li>
									<div class="ev-top">
										<span class="need">{item.need}</span>
										<span class="pc-pill {strengthMeta[item.strength].tone}">{strengthMeta[item.strength].label}</span>
									</div>
									<p class="proof">
										{item.proof}
										{#if item.guideUrl}<a href={item.guideUrl} rel="noreferrer">Guide<ExternalLink size={12} aria-hidden="true" /></a>{/if}
									</p>
								</li>
							{/each}
						</ul>
					</section>
				{/if}

				<section aria-labelledby="log-h">
					<div class="pc-sh"><h3 class="pc-sh__title" id="log-h">Activity</h3></div>
					<div class="pc-card is-flush log">
						<form class="log-add" method="POST" action="?/log" {@attach keepTyping(`log:${lead.id}`)} use:enhance={act('Update logged.')}>
							<input type="hidden" name="id" value={lead.id} />
							<input type="hidden" name="requestId" value={data.requestId} />
							<label class="pc-sr" for="log-text">Log an update for {lead.company}</label>
							<input id="log-text" name="text" maxlength="300" autocomplete="off" placeholder="Log an update" required />
							<button class="pc-btn pc-btn--sm" disabled={busy}>Log</button>
						</form>
						{#if lead.log.length}
							<ol>
								{#each lead.log.toReversed() as entry, i (`${entry.at}${i}`)}
									<li>
										<time class="pc-num when" datetime={entry.at}>{monthDay(entry.at)}</time>
										<span>{entry.text}</span>
									</li>
								{/each}
							</ol>
						{/if}
					</div>
				</section>

				<form class="delete" method="POST" action="?/delete">
					<input type="hidden" name="id" value={lead.id} />
					<button class="pc-btn pc-btn--plain danger">Delete lead</button>
				</form>
			</article>

			<Sheet id="next-step" title="Next step">
				<form class="sheet-form" method="POST" action="?/next" use:enhance={act('Next step saved.', lead.nextStep ? backToDay(lead) : undefined)}>
					<input type="hidden" name="id" value={lead.id} />
					<input type="hidden" name="version" value={lead.version} />
					<div class="pc-fields">
						<label class="pc-field">
							<span>Next step</span>
							<!-- svelte-ignore a11y_autofocus (the sheet was opened to write this) -->
							<input name="text" autofocus maxlength="300" autocomplete="off" required defaultValue={lead.nextStep?.text ?? ''} placeholder="Send the repository link" />
						</label>
						<label class="pc-field">
							<span>Due</span>
							<input name="dueOn" type="date" defaultValue={lead.nextStep?.dueOn ?? data.today} />
						</label>
						<label class="pc-field">
							<span>Time</span>
							<input name="time" type="time" defaultValue={lead.nextStep?.time ?? ''} />
						</label>
					</div>
					{#if nextProblem}<p class="pc-error" role="alert">{nextProblem}</p>{/if}
					<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={busy}>Save</button>
				</form>
			</Sheet>

			<Sheet id="stage-picker" title="Stage">
				<form method="POST" action="?/stage" use:enhance={act('Stage changed.', backToStage(lead))} aria-label="Stage">
					<input type="hidden" name="id" value={lead.id} />
					<input type="hidden" name="version" value={lead.version} />
					<ul class="pc-card is-flush pc-list stage-list">
						{#each summary.stages as s (s.stage)}
							<li>
								<button class="pc-row" name="stage" value={s.stage} aria-pressed={lead.stage === s.stage} disabled={busy}>
									<span class="pc-row__title">{s.label}</span>
									{#if lead.stage === s.stage}<Check size={18} strokeWidth={2.5} aria-hidden="true" />{/if}
								</button>
							</li>
						{/each}
					</ul>
				</form>
			</Sheet>
		{/if}
	</div>
</div>

{#if summary.sample}
	<Sheet id="clear-samples" title="Clear sample leads?">
		<p>This removes the {samples === 1 ? 'sample lead' : `${samples} sample leads`}, with anything you changed on them. It can't be undone.</p>
		<form method="POST" action="?/clearSamples">
			<button class="pc-btn pc-btn--lg pc-btn--primary wide">Clear sample leads</button>
		</form>
	</Sheet>
{/if}

<Sheet id="add-lead" title="Add lead" initiallyOpen={!!form && 'create' in form}>
	<form class="sheet-form" method="POST" action="?/create" use:enhance={create}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<div class="pc-fields">
			<label class="pc-field">
				<span>Company</span>
				<!-- svelte-ignore a11y_autofocus (the sheet was opened to write this) -->
				<input name="company" autofocus maxlength="120" autocomplete="off" required defaultValue={form && 'create' in form ? form.create?.company : ''} />
			</label>
			<label class="pc-field">
				<span>Role</span>
				<input name="role" maxlength="160" autocomplete="off" required defaultValue={form && 'create' in form ? form.create?.role : ''} />
			</label>
		</div>
		<div class="pc-fields">
			<label class="pc-field">
				<span>Next step</span>
				<input name="next" maxlength="300" autocomplete="off" placeholder="Apply" defaultValue={form && 'create' in form ? form.create?.next : ''} />
			</label>
			<label class="pc-field">
				<span>Due</span>
				<input name="dueOn" type="date" defaultValue={form && 'create' in form ? form.create?.dueOn : data.today} />
			</label>
		</div>
		{#if form && 'create' in form && form.create?.message}<p class="pc-error" role="alert">{form.create.message}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={busy}>{busy ? 'Adding…' : 'Add'}</button>
	</form>
</Sheet>

<style>
	.undo-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
		margin-bottom: var(--space-3);
		padding-block: var(--space-2);
	}
	.pc-sh.first {
		margin-top: var(--space-2);
	}
	.step {
		padding: var(--space-4);
	}
	.step-top {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.co {
		position: relative;
		text-decoration: none;
	}
	.co::after {
		content: '';
		position: absolute;
		inset: -15px -8px;
	}
	.more {
		min-height: var(--tap);
		color: var(--ink);
		font-size: 15px;
		font-weight: 600;
		text-decoration: none;
	}
	.wide {
		width: 100%;
	}
	#steps-h:focus {
		outline: none;
	}
	.step-text {
		margin-top: 6px;
		font-size: 16px;
		line-height: 22px;
		font-weight: 600;
		text-wrap: pretty;
	}
	.step .pc-actions {
		margin-top: var(--space-3);
	}
	.filters {
		margin-bottom: var(--space-3);
	}
	.filters .pc-num {
		color: inherit;
		opacity: 0.7;
	}
	.lead {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 4px;
		width: 168px;
		min-height: 156px;
		color: var(--ink);
		text-decoration: none;
	}
	/* As many even columns as the pane holds: three at 1440, four at 1920. */
	@media (min-width: 60rem) {
		.leads {
			display: grid;
			grid-template-columns: repeat(auto-fill, minmax(9rem, 1fr));
			align-items: stretch;
		}
		.leads > li {
			display: grid;
		}
		.lead {
			width: auto;
		}
	}
	.lead:hover,
	.lead[aria-current='true'] {
		background: var(--surface-2);
	}
	.avatar {
		width: 36px;
		height: 36px;
		margin-bottom: var(--space-2);
	}
	.lead .role {
		flex: 1;
		font-size: 13px;
		line-height: 17px;
	}
	.lead .pc-pill {
		margin-top: 4px;
	}
	.proof-row {
		align-items: flex-start;
	}
	.proof-top {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.proof-row a {
		color: var(--done);
		font-weight: 600;
	}
	.clear {
		display: grid;
		justify-items: center;
		margin-top: var(--space-4);
	}

	/* ---- Detail ---- */
	.detail {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		align-content: start;
		gap: var(--space-3);
		min-width: 0;
	}
	.back {
		margin-left: calc(var(--space-2) * -1);
	}
	.role {
		margin-top: var(--space-1);
		color: var(--ink-2);
	}
	/* The column's gap is part of the room above a section. */
	.detail section > .pc-sh {
		margin-top: var(--space-3);
	}
	.stage-change {
		justify-self: start;
	}
	.stage-list button {
		justify-content: space-between;
	}
	.next {
		display: grid;
		gap: var(--space-2);
	}
	.next-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.next-text {
		font-size: 17px;
		font-weight: 700;
		line-height: 23px;
		text-wrap: pretty;
	}
	.next-text.muted {
		color: var(--ink-2);
		font-weight: 500;
	}
	.next-actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-2);
	}
	.block {
		display: grid;
		gap: var(--space-2);
	}
	.fit {
		color: var(--ink-2);
		font-size: 14px;
	}
	.evidence li {
		display: grid;
		gap: var(--space-1);
		padding: var(--space-3) var(--space-4);
	}
	.ev-top {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.need {
		font-weight: 600;
	}
	.proof {
		color: var(--ink-2);
		font-size: 14px;
		text-wrap: pretty;
	}
	.proof a {
		display: inline-flex;
		align-items: center;
		gap: 0.2em;
		margin-inline-start: var(--space-1);
		color: var(--done);
		font-weight: 600;
		text-decoration: none;
	}
	.log-add {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-2) var(--space-2) var(--space-2) var(--space-4);
	}
	.log-add input {
		flex: 1;
		min-width: 0;
		min-height: var(--tap);
		border: 0;
		background: transparent;
		color: var(--ink);
		font-size: 16px;
	}
	.log-add input::placeholder {
		color: var(--ink-3);
	}
	.log-add:has(input:focus-visible) {
		box-shadow: inset 0 0 0 2px var(--ink);
	}
	.log-add input:focus-visible {
		outline: none;
	}
	.log ol > li {
		display: grid;
		grid-template-columns: 4rem minmax(0, 1fr);
		gap: var(--space-3);
		padding: var(--space-3) var(--space-4);
		box-shadow: inset 0 1px 0 var(--hairline);
		font-size: 14px;
	}
	.when {
		color: var(--ink-3);
	}
	.delete {
		display: flex;
		justify-content: center;
		margin-top: var(--space-3);
	}
	.danger {
		color: var(--danger);
	}
	.pc-error {
		margin-top: var(--space-2);
	}
	.sheet-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}

	/* Phones: the overview, or one lead. */
	@media (max-width: 59.999rem) {
		.career[data-has-lead='false'] .detail,
		.career[data-has-lead='true'] .pipeline {
			display: none;
		}
	}
	@media (min-width: 60rem) {
		.split {
			display: grid;
			grid-template-columns: minmax(22rem, 1fr) minmax(0, 1fr);
			align-items: start;
			gap: var(--space-8);
		}
		.detail {
			position: sticky;
			top: var(--space-6);
			padding-top: var(--space-2);
		}
		.back {
			display: none;
		}
	}
</style>
