<script lang="ts">
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { monthDay } from '#lib/dates.js';
	import type { GearLogged } from '#lib/server/plan.js';
	import { once } from '#lib/ui/action.js';

	/**
	 * After a weight was corrected in the gear: the sets logged with the old one, to give them the
	 * right one too. Only the owner knows whether it was a mistake or new gear. Sets with no weight
	 * can be filled in the same way, but aren't picked for them.
	 */
	type Corrected = { undone: boolean; workout: boolean; groups: { from: string; to: string; sets: string[] }[] };
	type Props = {
		offer: GearLogged | null;
		/** Leaves everything as it was logged. */
		leave: { href: string; label: string };
		answer: { corrected?: Corrected; correction?: string } | null | undefined;
	};
	let { offer, leave, answer }: Props = $props();

	/** Keeps the page's address, which says what is asked. */
	const action = $derived(`?${new URLSearchParams([['/correct', ''], ...[...page.url.searchParams].filter(([key]) => !key.startsWith('/'))])}`);

	type Group = GearLogged['groups'][number];
	type Weight = NonNullable<Group['from']>;
	const value = (weight: Weight | null) => (weight ? `${weight.weight} ${weight.unit}` : '');
	const nameOf = { dumbbells: 'dumbbells', kettlebell: 'a kettlebell' };
	const countText = (n: number) => (n === 1 ? '1 set' : `${n} sets`);
	/** One line for each exercise and day. */
	const linesOf = (group: Group) => {
		const lines = new Map<string, { name: string; day: string; sets: string[] }>();
		for (const { id, version, name, day } of group.sets) {
			const line = lines.get(name + day) ?? { name, day, sets: [] };
			line.sets.push(`${id}:${version}`);
			lines.set(name + day, line);
		}
		return [...lines.values()];
	};
	const groups = $derived((offer?.groups ?? []).map((group) => ({ ...group, lines: linesOf(group) })));

	/** How many are picked, for the button. */
	let form = $state<HTMLFormElement>();
	let picked = $state<number | null>(null);
	const count = $derived(picked ?? groups.reduce((sum, group) => sum + (group.from ? group.sets.length : 0), 0));
	const only = $derived(groups.length === 1 && groups[0].to.length === 1 ? ` to ${value(groups[0].to[0])}` : '');
	$effect(() => {
		void offer;
		picked = null;
	});
	const recount = () => {
		const checked = form?.querySelectorAll<HTMLInputElement>('input[data-sets]:checked') ?? [];
		picked = [...checked].reduce((sum, box) => sum + Number(box.dataset.sets), 0);
	};

	const corrected = $derived(answer?.corrected && !answer.corrected.undone ? answer.corrected : null);
	const correctedCount = $derived(corrected?.groups.reduce((sum, group) => sum + group.sets.length, 0) ?? 0);
</script>

{#if corrected}
	<section class="pc-card done" role="status">
		<p>
			{correctedCount
				? `${countText(correctedCount)} corrected${corrected.workout ? ', and the open workout' : ''}.`
				: 'The open workout has the new weights.'}
		</p>
		{#if correctedCount}
			<form method="POST" {action} use:enhance={once()}>
				<input type="hidden" name="undo" value="true" />
				{#each corrected.groups as { from, to, sets }, n (n)}
					<input type="hidden" name="group" value={n} />
					<input type="hidden" name="from:{n}" value={to} />
					<input type="hidden" name="to:{n}" value={from} />
					<input type="hidden" name="sets:{n}" value={sets.join(',')} />
				{/each}
				<button class="pc-btn pc-btn--sm">Undo</button>
			</form>
		{/if}
	</section>
{/if}
{#if offer}
	<section class="pc-card offer" aria-labelledby="offer-h">
		<h2 id="offer-h">Correct what you logged?</h2>
		<p class="pc-callout">If the old weight was a mistake, fix it in your sets too. If you got new gear, leave them.</p>
		<form method="POST" {action} bind:this={form} onchange={recount} use:enhance={once()}>
			{#each groups as group, n (n)}
				<fieldset>
					<legend>{group.from ? `Logged with ${value(group.from)}` : `Logged with ${nameOf[group.gear]}, no weight`}</legend>
					<input type="hidden" name="group" value={n} />
					<input type="hidden" name="from:{n}" value={value(group.from)} />
					{#each group.lines as line (line.name + line.day)}
						<label class="line">
							<input type="checkbox" name="sets:{n}" value={line.sets.join(',')} data-sets={line.sets.length} defaultChecked={!!group.from} />
							<span class="name">{line.name}</span>
							<span class="pc-row__meta">{countText(line.sets.length)} · {monthDay(`${line.day}T12:00:00`)}</span>
						</label>
					{/each}
					{#if group.to.length > 1}
						<div class="pc-chips" role="radiogroup" aria-label="Right weight">
							{#each group.to as to, i (value(to))}
								<label class="pc-chip"><input type="radio" name="to:{n}" value={value(to)} defaultChecked={i === 0} />{value(to)}</label>
							{/each}
						</div>
					{:else}
						<input type="hidden" name="to:{n}" value={value(group.to[0])} />
						{#if groups.length > 1}<p class="pc-footnote">Becomes {value(group.to[0])}</p>{/if}
					{/if}
				</fieldset>
			{/each}
			{#if offer.workout}
				<label class="line workout">
					<input type="checkbox" name="workout" value={offer.workout.id} defaultChecked />
					<span class="name">New targets for the open workout, {offer.workout.title}</span>
				</label>
			{/if}
			{#if answer?.correction}<p class="pc-error" role="alert">{answer.correction}</p>{/if}
			<div class="pc-actions">
				<button class="pc-btn pc-btn--primary">{count ? `Change ${countText(count)}${only}` : 'Update the workout'}</button>
				<a class="pc-btn" href={leave.href} data-sveltekit-replacestate>{leave.label}</a>
			</div>
		</form>
	</section>
{/if}

<style>
	.done {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-3);
	}
	.done p {
		margin: 0;
		font-weight: 600;
	}
	h2 {
		font-size: 18px;
		line-height: 24px;
		font-weight: 700;
	}
	.offer .pc-callout {
		margin-top: 2px;
	}
	fieldset {
		display: grid;
		gap: var(--space-1);
		min-width: 0;
		margin: var(--space-3) 0 0;
		padding: 0;
		border: 0;
	}
	legend {
		padding: 0;
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 600;
	}
	.line {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--tap);
		cursor: pointer;
	}
	.line.workout {
		margin-top: var(--space-3);
		padding-top: var(--space-2);
		border-top: 1px solid var(--hairline);
	}
	.line input {
		flex: none;
		width: 20px;
		height: 20px;
		margin: 0;
		accent-color: var(--ink);
	}
	.name {
		flex: 1;
		min-width: 0;
		font-size: 15px;
		font-weight: 600;
	}
	.line .pc-row__meta {
		flex: none;
	}
</style>
