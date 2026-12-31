<script lang="ts">
	import { enhance } from '$app/forms';
	import { page } from '$app/state';
	import { Check, CookingPot, Ellipsis, RefreshCw, ShoppingCart, Snowflake } from '@lucide/svelte';
	import { dayName, plusDays } from '#lib/dates.js';

	import { Changes, refreshKitchen, type Changed } from '#lib/kitchen/changes.svelte.js';
	import { byAisle, costLines, madeText, saidText, shopText, sizesNote } from '#lib/kitchen/groceries.js';
	import Eaters from '#lib/kitchen/Eaters.svelte';
	import Feeds from '#lib/kitchen/Feeds.svelte';
	import FoodList from '#lib/kitchen/FoodList.svelte';
	import MoreRecipes from '#lib/kitchen/MoreRecipes.svelte';
	import type { DinnerDay } from '#lib/server/contracts/food.js';
	import { wholeDishText } from '#lib/recipes.js';
	import { capital } from '#lib/text.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { closeSheet } from '#lib/ui/sheet.svelte.js';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Food · Dinners: a few dishes for the next seven days with their leftovers in between, each with
	 * why, and what to buy for them. A suggestion: nothing is kept until the list is made.
	 */
	let { data, form }: PageProps = $props();
	const changes = new Changes();
	const week = $derived(data.week);
	const query = $derived(data.minutes ? `&minutes=${data.minutes}` : '');

	const label = (day: string) => (day === data.today ? 'Today' : day === plusDays(data.today, 1) ? 'Tomorrow' : dayName(day));
	const title = (day: DinnerDay) =>
		day.kind === 'out' ? 'Not cooking' : !day.dish ? 'Nothing fits yet' : day.kind === 'leftovers' ? `Leftovers: ${day.dish.name}` : day.dish.name;
	const about = (day: DinnerDay) =>
		[day.done ? 'Cooked today' : day.why, day.kind === 'cook' && day.dish?.totalMinutes && !day.why.includes(' min') ? `${day.dish.totalMinutes} min` : null, day.trains ? 'Training day' : null]
			.filter(Boolean)
			.join(' · ');
	/** How much of it is made, and what is in all of that when nobody says how many it feeds. */
	const much = (day: DinnerDay) => {
		if (day.kind !== 'cook' || day.done || !day.dish) return '';
		const { made, whole } = day.dish;
		const all = data.numbersOff ? null : wholeDishText(whole, made && madeText(made) ? 'that' : 'the whole dish');
		return capital([made && madeText(made), all?.toLowerCase()].filter(Boolean).join(', '));
	};

	const undo = (action: string, fields: Record<string, string>) => ({
		label: 'Undo',
		run: async () => {
			const result = await postAction(`/food/dinners?/${action}`, fields);
			const refreshed = await refreshKitchen();
			if (result.type !== 'success') showToast(problemText(result, refreshed, "Couldn't undo it. Try again."));
		}
	});
	const said = (action: string, fields: Record<string, string>) => ({ message }: Changed) => showToast(message || 'Saved.', undo(action, fields));

	const groups = $derived(byAisle(week.buy.filter((line) => !line.listed)));
	const toCheck = $derived(week.check.filter((line) => !line.listed));
	const cost = $derived(costLines(week));
	const sizes = $derived(sizesNote(groups.flatMap((group) => group.lines)));
	const listed = $derived([...week.buy, ...week.check].filter((line) => line.listed).length);
	const cooks = $derived(week.days.filter((day) => day.kind === 'cook').length);
	/** How much to make of a dish can't be told without how many it feeds or what is in it. One is asked about at a time, the next to be cooked. */
	const asked = $derived(week.days.find((day) => day.kind === 'cook' && !day.done && day.dish?.servings === null && !day.dish.whole));
	const worked = $derived(!data.numbersOff && week.days.some((day) => day.dish?.whole || (day.dish?.about && day.dish.proteinG !== null)));
	const forDishes = (dishes: readonly string[]) => (dishes.length > 2 ? `for ${dishes.length} dishes` : `for ${dishes.join(' and ')}`);
</script>

<svelte:head><title>Dinners · Food</title></svelte:head>

{#snippet dayForm(action: string, day: DinnerDay, text: string, done: (changed: Changed) => unknown)}
	<form method="POST" action="?/{action}{query}" use:enhance={changes.submit(async (changed) => { await closeSheet(); done(changed); })}>
		<input type="hidden" name="day" value={day.day} />
		{#if day.dish}<input type="hidden" name="dishId" value={day.dish.dishId} />{/if}
		<button class="pc-btn pc-btn--lg">{text}</button>
	</form>
{/snippet}

<div class="page dinners">
	<nav class="pc-chips is-scroll" aria-label="How long cooking may take">
		<a class="pc-chip" href="/food/dinners" aria-current={data.minutes === null ? 'true' : undefined} data-sveltekit-noscroll data-sveltekit-replacestate>Any time</a>
		{#each data.limits as limit (limit)}
			<a class="pc-chip" href="?minutes={limit}" aria-current={data.minutes === limit ? 'true' : undefined} data-sveltekit-noscroll data-sveltekit-replacestate>{limit} min or less</a>
		{/each}
	</nav>
	{#if form?.message ?? changes.problem}<p class="pc-error" role="alert">{form?.message ?? changes.problem}</p>{/if}
	{#if data.foods && !data.numbersOff && !data.source}<FoodList list={data.foods} requestId={data.requestId} {changes} />{/if}

	<div class="cols">
		<section aria-labelledby="days-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="days-h">Next 7 days</h2>
				{#if cooks}<span class="pc-sh__meta">cook {cooks} {cooks === 1 ? 'time' : 'times'}</span>{/if}
				{#if week.eatersSaid}<a class="pc-sh__link" href="#eaters">For {week.eaters === 1 ? 'you' : week.eaters}</a>{/if}
			</div>
			{#if cooks && !week.eatersSaid}<div class="pc-card who"><Eaters eaters={week.eaters} said={false} {query} /></div>{/if}
			<ol class="pc-card is-flush pc-list">
				{#each week.days as day (day.day)}
					<li class="day">
						<span class="pc-thumb" aria-hidden="true">
							<CookingPot size={20} />
							{#if day.dish?.imageUrl}<img src={day.dish.imageUrl} alt="" loading="lazy" decoding="async" onerror={(e) => e.currentTarget.remove()} />{/if}
						</span>
						<div class="what">
							<h3 class="pc-caption">{label(day.day)}</h3>
							{#if day.dish}
								<a class="pc-row__title dish" href="/food/recipes/{encodeURIComponent(day.dish.recipeId)}">{title(day)}</a>
							{:else}<span class="pc-row__title quiet">{title(day)}</span>{/if}
							{#if about(day)}<span class="pc-row__meta">{about(day)}</span>{/if}
							{#if much(day)}<span class="pc-row__meta">{much(day)}</span>{/if}
						</div>
						{#if !day.done}
							{#if day.dish}
								{@const { recipeId } = day.dish}
								<form method="POST" action="?/swap{query}" use:enhance={changes.submit(said('choose', { day: day.day, recipeId, kind: day.kind ?? 'cook' }))}>
									<input type="hidden" name="day" value={day.day} />
									<button class="pc-iconbtn" name="recipeId" value={recipeId} aria-label="Something else than {day.dish.name}, {label(day.day)}"><RefreshCw size={18} aria-hidden="true" /></button>
								</form>
							{/if}
							<a class="pc-iconbtn" href="#dinner-{day.day}" aria-label="More for {label(day.day)}"><Ellipsis size={18} aria-hidden="true" /></a>
						{/if}
					</li>
					{#if day === asked && day.dish}
						<li class="ask">{#key day.dish.recipeId}<Feeds recipeId={day.dish.recipeId} name={day.dish.name} takes={day.dish.takes} {query} />{/key}</li>
					{/if}
				{/each}
			</ol>
			<p class="pc-section-note">
				Only a suggestion: skip or swap any of it. A dish is dinner twice at most, and leftovers count for 4 days.
				{#if worked}"About" is worked out from the ingredients with USDA data. For the whole dish it was within a third for 9 of 10 recipes we could check.{/if}
			</p>
			{#if data.source}
				<MoreRecipes source={data.source} requestId={data.requestId} {changes} />
				{#if data.foods && !data.numbersOff}<FoodList list={data.foods} requestId={data.requestId} {changes} />{/if}
			{/if}
			{#if week.big.length}
				<section aria-labelledby="big-h">
					<div class="pc-sh"><h2 class="pc-sh__title" id="big-h">Big pots, for a day with time</h2></div>
					<ul class="pc-card is-flush pc-list">
						{#each week.big as { dish, day } (dish.dishId)}
							<li class="day">
								<div class="what big">
									<a class="pc-row__title dish" href="/food/recipes/{encodeURIComponent(dish.recipeId)}">{dish.name}</a>
									{#if dish.made && madeText(dish.made)}<span class="pc-row__meta">{madeText(dish.made)}</span>{/if}
								</div>
								<form method="POST" action="?/choose{query}" use:enhance={changes.submit(() => showToast(`${dish.name} is planned.`, undo('suggest', { day })))}>
									<input type="hidden" name="day" value={day} />
									<button class="pc-btn pc-btn--sm" name="recipeId" value={dish.recipeId} aria-label="Cook {dish.name} {label(day)}">{label(day)}</button>
								</form>
							</li>
						{/each}
					</ul>
				</section>
			{/if}
		</section>

		<section aria-labelledby="buy-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="buy-h">To buy for them</h2>
				<a class="pc-sh__link" href="/food/shopping">Shopping list</a>
			</div>
			{#if listed}
				<p class="pc-card on-list"><Check size={18} aria-hidden="true" /> {listed} {listed === 1 ? 'thing' : 'things'} for these dinners {listed === 1 ? 'is' : 'are'} on your shopping list.</p>
			{/if}
			{#if groups.length || toCheck.length}
				<form class="buy" method="POST" action="?/list{query}" use:enhance={changes.submit(({ message }) => showToast(message || 'Saved.'))}>
					{#each groups as group (group.aisle)}
						<h3 class="pc-caption aisle">{group.label}</h3>
						<ul class="pc-card is-flush pc-list">
							{#each group.lines as line (line.food)}
								{@const { pick, needs, paid } = shopText({ name: line.name, quantity: line.amount?.quantity ?? null, unit: line.amount?.unit ?? null, purchase: line.purchase })}
								<li>
									<label class="pc-row need">
										<input type="checkbox" name="food" value={line.food} defaultChecked />
										<span class="pc-row__body">
											<span class="pc-row__title">{capital(line.name)}{#if pick}<span class="amount pc-num">{pick}</span>{/if}</span>
											{#if line.said}<span class="pc-row__meta">{saidText(line.said)}</span>{/if}
											<span class="pc-row__meta">{capital([needs, paid, forDishes(line.dishes)].filter(Boolean).join(' · '))}</span>
											{#if line.freeze}<span class="pc-row__meta cold"><Snowflake size={12} aria-hidden="true" /> Freeze what isn't cooked in 2 days</span>{/if}
										</span>
									</label>
								</li>
							{/each}
						</ul>
					{/each}
					{#if toCheck.length}
						<h3 class="pc-caption aisle">Look first: is there enough?</h3>
						<ul class="pc-card is-flush pc-list">
							{#each toCheck as line (line.food)}
								<li>
									<label class="pc-row need">
										<input type="checkbox" name="food" value={line.food} />
										<span class="pc-row__body">
											<span class="pc-row__title">{capital(line.name)}</span>
											<span class="pc-row__meta">You have some, {line.doubt === 'past' ? 'past its date by then' : 'but not how much'}. Needs {line.line}</span>
										</span>
									</label>
								</li>
							{/each}
						</ul>
					{/if}
					<button class="pc-btn pc-btn--lg pc-btn--primary"><ShoppingCart size={18} aria-hidden="true" />Put these on my list</button>
				</form>
			{:else if !listed}
				<div class="pc-empty">
					<span class="pc-empty__icon"><ShoppingCart size={24} aria-hidden="true" /></span>
					<p class="pc-empty__title">{cooks ? 'Nothing to buy' : 'No dinners to shop for'}</p>
					{#if !cooks && data.minutes}<div class="pc-actions"><a class="pc-btn" href={page.url.pathname}>Any time</a></div>{/if}
				</div>
			{/if}
			{#each cost as line (line)}<p class="pc-section-note">{line}</p>{/each}
			{#if sizes}<p class="pc-section-note">{sizes}</p>{/if}
		</section>
	</div>
</div>

{#each week.days.filter((day) => !day.done) as day (day.day)}
	<Sheet id="dinner-{day.day}" title={title(day)}>
		<div class="choices">
			{#if day.kind !== 'out'}{@render dayForm('out', day, "Not cooking that day", said('suggest', { day: day.day }))}{/if}
			{#if day.chosen}{@render dayForm('suggest', day, 'Back to a suggestion', ({ message }) => showToast(message || 'Saved.'))}{/if}
			{#if day.dish}{@render dayForm('refuse', day, 'Never suggest this dish', said('allow', { dishId: day.dish.dishId }))}{/if}
			{#if day.dish && (day.dish.servings === null || day.dish.servingsSaid)}
				<div class="pc-card feeds"><Feeds recipeId={day.dish.recipeId} name={day.dish.name} said={day.dish.servings} takes={day.dish.takes} {query} onsaid={closeSheet} /></div>
			{/if}
		</div>
	</Sheet>
{/each}
<Sheet id="eaters" title="Who eats">
	<Eaters eaters={week.eaters} said={week.eatersSaid} {query} onsaid={closeSheet} />
</Sheet>

<style>
	.day {
		display: flex;
		align-items: center;
		gap: var(--space-1);
		padding: var(--space-3) var(--space-2) var(--space-3) var(--space-4);
	}
	.feeds {
		padding: var(--space-4) var(--space-4) var(--space-2);
	}
	.ask {
		padding: 0 var(--space-4) var(--space-2);
		border-top: 0;
	}
	.who {
		margin-bottom: var(--space-3);
	}
	.what.big {
		padding-left: 0;
	}
	.what {
		flex: 1;
		min-width: 0;
		padding-left: var(--space-2);
	}
	.what .pc-caption {
		color: var(--ink-3);
	}
	/* As tall as a finger, without a taller row. */
	.dish {
		margin-block: -11px;
		padding-block: 11px;
		color: inherit;
		text-decoration: none;
	}
	.dish:hover {
		text-decoration: underline;
	}
	.quiet {
		color: var(--ink-3);
	}
	.choices {
		display: grid;
		gap: var(--space-2);
	}
	.choices .pc-btn {
		width: 100%;
	}
	.aisle {
		margin: var(--space-4) var(--space-1) var(--space-2);
		color: var(--ink-2);
	}
	.aisle:first-child {
		margin-top: 0;
	}
	.need input {
		flex: none;
		width: 22px;
		height: 22px;
		margin: 0;
		accent-color: var(--positive);
	}
	.on-list {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0 0 var(--space-3);
	}
	.on-list :global(svg) {
		flex: none;
		color: var(--positive);
	}
	.amount {
		white-space: nowrap;
		margin-left: var(--space-2);
		color: var(--ink-2);
	}
	.cold {
		color: var(--done);
	}
	.cold :global(svg) {
		display: inline;
		vertical-align: -2px;
	}
	.buy .pc-btn--lg {
		width: 100%;
		margin-top: var(--space-4);
	}
	.pc-error {
		padding-top: var(--space-2);
	}
	@media (max-width: 22rem) {
		.day .pc-thumb {
			display: none;
		}
		.what {
			padding-left: 0;
		}
	}
	@media (min-width: 60rem) {
		.cols {
			display: grid;
			grid-template-columns: repeat(2, minmax(0, 1fr));
			gap: 0 var(--space-6);
		}
	}
</style>
