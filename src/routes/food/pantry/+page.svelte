<script lang="ts">
	import { enhance, type SubmitFunction } from '$app/forms';
	import { invalidate } from '$app/navigation';
	import { ChevronRight, CookingPot, ListChecks, Package, Plus, Refrigerator, ScanBarcode, Search, ShoppingCart, Snowflake, X } from '@lucide/svelte';
	import { monthDay, noon } from '#lib/dates.js';
	import { amountText } from '#lib/kitchen/amounts.js';
	import BatchControls from '#lib/kitchen/BatchControls.svelte';
	import { Changes, refreshKitchen } from '#lib/kitchen/changes.svelte.js';
	import { due, foods, isGone, leftoverDays, placeLabel, places, sameFood, soonest, totalText, type Food } from '#lib/kitchen/shelf.js';
	import type { PantryItem, PastItem } from '#lib/server/pantry.js';
	import { BackSheet } from '#lib/sheets/back.svelte.js';
	import { capital } from '#lib/text.js';
	import { postAction, problemText } from '#lib/ui/action.js';
	import BarcodeScanner from '#lib/ui/BarcodeScanner.svelte';
	import { keepTyping } from '#lib/sheets/typing.js';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Food · Pantry (StPantry): shelves with one tile per food. What to use soon comes first, with
	 * dishes that use it. A tile opens the food to correct it; Add takes a scan, typed lines, what
	 * was added before and what Money says was bought.
	 */
	let { data, form }: PageProps = $props();

	const icons = { fridge: Refrigerator, freezer: Snowflake, pantry: Package };
	/** A shelf longer than this shows whole on request. */
	const shelfLength = 9;
	const changes = new Changes();

	// ---- Search (server-side without JavaScript, live with it) ----
	let typed = $state<string | null>(null);
	const query = $derived((typed ?? data.q).trim().toLowerCase());
	const shown = $derived((data.pantry ?? []).filter((i) => !query || i.name.toLowerCase().includes(query)));
	const soon = $derived(foods(shown).filter((food) => soonest(food.batches, data.today)?.soon));
	const shelves = $derived([
		{ id: 'soon', label: 'Use soon', foods: soon },
		...places.map((p) => ({ ...p, foods: foods(shown.filter((i) => i.location === p.id)).sort((a, b) => a.name.localeCompare(b.name)) }))
	]);
	const names = $derived(new Map(soon.map((food) => [food.batches[0].foodKey, food.name])));

	// ---- What ran out lately ----
	const listed = $derived(new Set(data.toBuy?.map((line) => line.foodKey)));
	const lately = $derived.by(() => {
		const from = Date.parse(`${data.today}T00:00:00Z`) - 14 * 86_400_000;
		const inStock = new Set(foods(data.pantry ?? []).map((food) => food.key));
		const gone = new Map<string, PantryItem>();
		for (const item of shown) {
			const key = item.foodKey ?? item.id;
			if (!isGone(item) || item.cookId || inStock.has(key) || Date.parse(item.updatedAt) < from) continue;
			if ((gone.get(key)?.updatedAt ?? '') < item.updatedAt) gone.set(key, item);
		}
		return [...gone.values()].sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
	});

	// ---- One food ----
	let picked = $state<string | null>(null);
	const itemSheet = new BackSheet('pantry-item');
	const item = $derived(data.pantry?.find((i) => i.id === (picked ?? data.item)) ?? null);
	const batches = $derived(item && data.pantry ? sameFood(data.pantry, item).filter((batch) => !isGone(batch)) : []);
	// `bind:open` below: a plain `open` would be written again by every refresh.
	/** The batch whose controls show: the first one until another is chosen, '' for none. */
	let unfolded = $state<string | null>(null);
	const isUnfolded = (id: string, i: number) => (unfolded === null ? i === 0 : unfolded === id);
	function unfold(id: string, i: number, open: boolean) {
		if (open) unfolded = id;
		else if (isUnfolded(id, i)) unfolded = '';
	}
	function open(event: MouseEvent, id: string) {
		event.preventDefault();
		picked = id;
		unfolded = null;
		itemSheet.open = true;
	}
	const onList = $derived(!!item?.foodKey && listed.has(item.foodKey));
	const facts = (batch: PantryItem) => [amountText(batch), placeLabel(batch.location), due(batch, data.today)?.text].filter(Boolean).join(' · ');

	// ---- Add ----
	const addSheet = new BackSheet('add-item');
	const draftKey = 'coach:pantry-add';
	const draft = $derived(form && 'add' in form ? form.add : null);
	const single = $derived(form && 'item' in form && form.item && 'barcode' in form.item ? form.item : null);
	/** The form for one item says its own problems. */
	const oneItem = new Changes();
	let oneOpen = $derived(!!single);
	let oneForm = $state<HTMLFormElement>();
	let lines = $state('');
	let addedNow = $state<string[]>([]);
	const added = $derived([...addedNow, ...data.added].flatMap((id) => data.pantry?.find((i) => i.id === id) ?? []));
	/** A scanned barcode no source knows: it only needs a name. */
	let unknown = $state<{ code: string; message: string } | null>(null);
	let scanning = $state(false);
	// What was typed outlives a reload.
	$effect(() => {
		lines = sessionStorage.getItem(draftKey) ?? '';
	});
	function keep(event: Event) {
		lines = (event.currentTarget as HTMLTextAreaElement).value;
		sessionStorage.setItem(draftKey, lines);
	}
	const justAdded = (changed: unknown) => {
		const items = ((changed as { added?: PantryItem[] }).added ?? []).map((i) => i.id);
		addedNow = [...items, ...addedNow.filter((id) => !items.includes(id))];
	};
	const typedAdded = (changed: unknown) => {
		justAdded(changed);
		lines = '';
		sessionStorage.removeItem(draftKey);
	};
	/** The line being typed was added as it was last time; the ones before it stay. */
	function finishLine() {
		lines = lines.slice(0, lines.lastIndexOf('\n') + 1);
		sessionStorage.setItem(draftKey, lines);
	}
	async function scanned(code: string) {
		if (scanning) return;
		scanning = true;
		unknown = null;
		const result = await postAction('?/addItem', { barcode: code, requestId: crypto.randomUUID() });
		const refreshed = await refreshKitchen();
		scanning = false;
		if (result.type === 'success') return justAdded(result.data);
		if (result.type === 'failure' && result.status < 500) unknown = { code, message: String(result.data?.message) };
		else showToast(problemText(result, refreshed, "Couldn't look up that barcode. Try again."));
	}
	async function takeOut(id: string, name: string) {
		const result = await postAction('?/remove', { id });
		const refreshed = await refreshKitchen();
		if (result.type !== 'success') return showToast(problemText(result, refreshed, "Couldn't remove it. Try again."));
		addedNow = addedNow.filter((other) => other !== id);
		showToast(`Took ${name} out again.`);
	}
	// Added before: what the line being typed could be, else what isn't in the kitchen now.
	const typing = $derived(lines.split('\n').at(-1)!.replace(/^[\d.,/ ]+/, '').trim().toLowerCase());
	const again = $derived(
		(data.past ?? []).filter((p) => (typing ? p.name.toLowerCase().includes(typing) : !p.inKitchen)).slice(0, typing ? 3 : 6)
	);

	// ---- Staples ----
	const staplesSubmit: SubmitFunction = () => async ({ result, update }) => {
		// A 409 reloads the latest list; the message says why.
		await update();
		if (result.type === 'failure' && result.status === 409) await invalidate('coach:kitchen');
		if (result.type === 'failure') showToast(String((result.data?.staples as { message?: string } | undefined)?.message ?? "Couldn't save staples."));
	};
</script>

<svelte:head><title>Pantry · Food</title></svelte:head>

{#snippet tile(food: Food)}
	{@const first = food.batches[0]}
	{@const Icon = icons[first.location]}
	{@const when = soonest(food.batches, data.today)}
	<li>
		<a class="pc-product" href="?item={encodeURIComponent(first.id)}#pantry-item" onclick={(e) => open(e, first.id)}>
			<span class="pc-product__img">
				<Icon size={22} strokeWidth={1.7} aria-hidden="true" />
				{#if when?.soon}<span class="pc-dot pc-dot--soon"></span>{/if}
			</span>
			<span class="pc-product__name" class:is-long={/\S{13}/.test(food.name)} title={capital(food.name)}>{capital(food.name)}</span>
			<span class="pc-product__qty">{capital(totalText(food.batches))}{when ? ` · ${when.text}` : ''}</span>
		</a>
	</li>
{/snippet}

{#snippet asBefore(p: PastItem)}
	<input type="hidden" name="requestId" value={data.requestId} />
	<input type="hidden" name="name" value={p.name} />
	{#if p.quantity !== null}<input type="hidden" name="quantity" value={p.quantity} />{/if}
	<input type="hidden" name="unit" value={p.unit} />
	<input type="hidden" name="location" value={p.location} />
{/snippet}

<div class="page pantry">
<div class="pc-cols"><div>
	<div class="pc-searchrow">
		<form class="pc-search" method="GET" role="search" data-sveltekit-keepfocus data-sveltekit-replacestate data-sveltekit-noscroll>
			<Search size={18} aria-hidden="true" />
			<label class="pc-sr" for="pantry-q">Search your pantry</label>
			<input id="pantry-q" type="search" name="q" value={data.q} placeholder="Search your pantry" autocomplete="off" oninput={(e) => (typed = e.currentTarget.value)} />
		</form>
		<a class="pc-iconbtn is-filled" href="#add-item" aria-label="Add to pantry or scan a barcode"><ScanBarcode size={20} aria-hidden="true" /></a>
	</div>
	<nav class="tools" aria-label="Kitchen">
		<a class="pc-btn" href="/food/shopping"><ShoppingCart size={16} aria-hidden="true" />Shopping list{#if data.toBuy?.length}<span class="pc-num count">{data.toBuy.length}</span>{/if}</a>
		{#if data.pantry?.some((i) => !isGone(i))}<a class="pc-btn" href="/food/pantry/check"><ListChecks size={16} aria-hidden="true" />Check shelves</a>{/if}
	</nav>

	{#if data.pantry === null}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><Package size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Couldn't load the pantry</p>
			<p class="pc-empty__body">The pantry service didn't answer.</p>
			<div class="pc-actions"><a class="pc-btn" href="/food/pantry">Try again</a></div>
		</div>
	{:else if !data.pantry.some((i) => !isGone(i))}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><Package size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Nothing in your pantry</p>
			<p class="pc-empty__body">Scan or add what you have. Cook ranks dishes by it.</p>
			<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="#add-item">Add to pantry</a></div>
		</div>
	{:else if !shelves.some((shelf) => shelf.foods.length)}
		<p class="pc-section-note none" role="status">Nothing in your pantry matches “{query}”.</p>
	{:else}
		{#each shelves as shelf (shelf.id)}
			{#if shelf.foods.length}
				{@const whole = !!query || data.all === shelf.id}
				<section aria-labelledby="{shelf.id}-h">
					<div class="pc-sh">
						<h2 class="pc-sh__title" id="{shelf.id}-h">{shelf.label}</h2>
						{#if shelf.foods.length > shelfLength && !query}
							<a class="pc-sh__meta" href={whole ? '/food/pantry' : `?all=${shelf.id}#${shelf.id}-h`} data-sveltekit-noscroll>{whole ? 'Show fewer' : `Show all ${shelf.foods.length}`}</a>
						{:else}<span class="pc-sh__meta">{shelf.foods.length}</span>{/if}
					</div>
					<ul class="pc-shelf" class:whole aria-labelledby="{shelf.id}-h">
						{#each whole ? shelf.foods : shelf.foods.slice(0, shelfLength) as food (food.key)}{@render tile(food)}{/each}
					</ul>
					{#if shelf.id === 'soon' && data.dishes.length && !query}
						<ul class="pc-card is-flush pc-list dishes" aria-label="Dishes that use them">
							{#each data.dishes as dish (dish.id)}
								<li>
									<a class="pc-row" href="/food/recipes/{encodeURIComponent(dish.id)}">
										<span class="pc-row__lead"><CookingPot size={20} aria-hidden="true" /></span>
										<span class="pc-row__body">
											<span class="pc-row__title">{dish.name}</span>
											<span class="pc-row__meta">Uses {dish.uses.map((key) => names.get(key)?.toLowerCase() ?? key).join(', ')} · {dish.have} of {dish.need} on hand</span>
										</span>
										<ChevronRight class="pc-row__chev" size={18} aria-hidden="true" />
									</a>
								</li>
							{/each}
						</ul>
					{/if}
				</section>
			{/if}
		{/each}
	{/if}
	{#if lately.length}
		<details class="pc-card gone">
			<summary>Ran out lately <span class="pc-num">{lately.length}</span></summary>
			<ul class="pc-list">
				{#each lately as it (it.id)}
					<li class="pc-row">
						<a class="pc-row__body" href="/food/pantry/{encodeURIComponent(it.id)}"><span class="pc-row__title">{capital(it.name)}</span></a>
						{#if it.foodKey && listed.has(it.foodKey)}<span class="pc-row__trail">On the list</span>{:else}
							<form method="POST" action="?/ranOut" use:enhance={changes.submit()}>
								<input type="hidden" name="requestId" value={data.requestId} />
								<button class="pc-btn pc-btn--sm" name="name" value={it.name} aria-label="Add {it.name} to the shopping list">Add to list</button>
							</form>
						{/if}
					</li>
				{/each}
			</ul>
		</details>
	{/if}

	</div><div>
	{#if data.staples}
		<section id="staples" aria-labelledby="staples-h">
			<div class="pc-sh">
				<h2 class="pc-sh__title" id="staples-h">Staples</h2>
				<span class="pc-sh__meta">not counted in suggestions</span>
			</div>
			<div class="pc-card staples">
				<ul class="pc-chips" aria-label="Staples">
					{#each data.staples.pantryStaples as staple (staple)}
						<li>
							<form method="POST" action="?/staples" use:enhance={staplesSubmit}>
								<input type="hidden" name="version" value={data.staples.version} />
								<button class="pc-chip is-soft" name="remove" value={staple} aria-label="Remove {staple}">{staple} <X size={14} aria-hidden="true" /></button>
							</form>
						</li>
					{:else}
						<li class="pc-footnote">None. Every recipe line counts.</li>
					{/each}
				</ul>
				<form class="pc-field add-staple" method="POST" action="?/staples" use:enhance={staplesSubmit}>
					<input type="hidden" name="version" value={data.staples.version} />
					<label class="pc-sr" for="staple-add">Add a staple</label>
					<input id="staple-add" name="add" maxlength="40" autocomplete="off" placeholder="Add a staple, e.g. olive oil" />
					<button class="pc-btn pc-btn--sm">Add</button>
				</form>
				{#if form?.staples?.message}<p class="error" role="alert">{form.staples.message}</p>{/if}
			</div>
		</section>
	{/if}

	</div></div>
</div>

<Sheet id="pantry-item" title={item ? capital(item.name) : 'Item'} bind:open={itemSheet.open} initiallyOpen={!!data.item} closeLabel="Done">
	{#if item && !batches.length}
		<div class="over" role="status">
			<p class="pc-callout">None left.{onList ? ' It is on your shopping list.' : ''}</p>
			{#if !item.cookId && !onList}
					<form method="POST" action="?/ranOut" use:enhance={changes.submit()}>
						<input type="hidden" name="requestId" value={data.requestId} />
						<button class="pc-btn pc-btn--lg pc-btn--primary" name="name" value={item.name}>Add to shopping list</button>
					</form>
			{/if}
			{#if item.lastEvent}
				<form method="POST" action="?/undo" use:enhance={changes.submit()}>
					<input type="hidden" name="requestId" value={data.requestId} />
					<button class="pc-btn pc-btn--lg" name="event" value={item.lastEvent}>Undo</button>
				</form>
			{/if}
		</div>
	{:else if item}
		{#each batches as batch, i (batch.id)}
			{#if batches.length === 1}
				<p class="pc-section-note facts">{facts(batch)}</p>
				<BatchControls item={batch} requestId={data.requestId} {changes} />
			{:else}
				<details class="pc-card batch" name="batch" bind:open={() => isUnfolded(batch.id, i), (open) => unfold(batch.id, i, open)}>
					<summary>{capital(facts(batch))}</summary>
					<BatchControls item={batch} requestId={data.requestId} {changes} />
				</details>
			{/if}
		{/each}
		{#if batches.some((batch) => due(batch, data.today)?.estimated)}
			<p class="pc-footnote">No date of its own. <a href={leftoverDays.href} rel="noreferrer">{leftoverDays.source}</a>: leftovers keep {leftoverDays.from} to {leftoverDays.to} days in the fridge.</p>
		{/if}
		<div class="more">
			{#if item.cookId}<a class="pc-btn" href="/food/pantry/{encodeURIComponent(item.id)}">Eat some</a>
			{:else if item.foodKey}<a class="pc-btn" href="/food/cook?uses={encodeURIComponent(item.foodKey)}"><CookingPot size={16} aria-hidden="true" />Cook with it</a>{/if}
			<a class="pc-btn pc-btn--plain" href="/food/pantry/{encodeURIComponent(item.id)}">Date and history</a>
		</div>
	{:else}
		<p class="pc-callout">That item is no longer in the pantry.</p>
	{/if}
</Sheet>

<Sheet id="add-item" title="Add to pantry" bind:open={addSheet.open} initiallyOpen={!!draft || !!single || data.added.length > 0} closeLabel="Done">
	<BarcodeScanner ondetect={scanned} />
	{#if unknown}
		<form class="named" method="POST" action="?/addItem" use:enhance={changes.submit((changed) => { justAdded(changed); unknown = null; })}>
			<input type="hidden" name="barcode" value={unknown.code} />
			<p class="pc-section-note" role="alert">{unknown.message}</p>
			<div class="pc-field"><label for="unknown-name">Name</label><input id="unknown-name" name="name" maxlength="80" required autocomplete="off" /><button class="pc-btn pc-btn--sm">Add</button></div>
		</form>
	{/if}
	<label class="typed">
		<span>One on each line</span>
		<textarea name="lines" form="add-lines" rows="3" maxlength="8000" required autocomplete="off" placeholder={'2 cans black beans\n500 g rice\nGarlic'} value={draft?.lines ?? lines} oninput={keep}></textarea>
	</label>
	{#if typing && again.length}
		<div class="pc-chips matches" role="group" aria-label="Same as last time">
			{#each again as p (p.foodKey)}
				<form method="POST" action="?/addItem" use:enhance={changes.submit((changed) => { justAdded(changed); finishLine(); })}>
					{@render asBefore(p)}
					<button class="pc-chip"><Plus size={14} aria-hidden="true" />{capital(p.name)}{p.quantity === null ? '' : ` · ${amountText(p)}`}</button>
				</form>
			{/each}
		</div>
	{/if}
	<form class="composer" id="add-lines" method="POST" action="?/add" use:enhance={changes.submit(typedAdded)}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<fieldset class="pc-labelled">
			<legend>Kept in</legend>
			<div class="pc-seg">
				<label><input type="radio" name="location" value="" defaultChecked={!draft?.location} />Last place</label>
				{#each places as place (place.id)}
					<label><input type="radio" name="location" value={place.id} defaultChecked={draft?.location === place.id} />{place.label}</label>
				{/each}
			</div>
		</fieldset>
		{#if changes.problem ?? (draft && form?.message)}<p class="error" role="alert">{changes.problem ?? form?.message}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary">Add</button>
	</form>
	<div aria-live="polite">
		{#if added.length}
			<h3 class="pc-caption">Added</h3>
			<ul class="pc-card is-flush pc-list">
				{#each added as it (it.id)}
					<li class="pc-row">
						<span class="pc-row__body"><span class="pc-row__title">{capital(it.name)}</span><span class="pc-row__meta">{capital(amountText(it))} · {placeLabel(it.location)}</span></span>
						<form method="POST" action="?/remove" onsubmit={(e) => { e.preventDefault(); void takeOut(it.id, it.name); }}>
							<button class="pc-btn pc-btn--sm" name="id" value={it.id} aria-label="Undo adding {it.name}">Undo</button>
						</form>
					</li>
				{/each}
			</ul>
		{/if}
	</div>
	{#if data.bought?.length}
		<section aria-labelledby="bought-h">
			<h3 class="pc-caption" id="bought-h">Bought, from Money</h3>
			<ul class="pc-card is-flush pc-list">
				{#each data.bought as b (b.requestId)}
					<li class="pc-row">
						<span class="pc-row__body"><span class="pc-row__title">{b.name}</span><span class="pc-row__meta">{amountText(b)} · {monthDay(noon(b.boughtOn))}</span></span>
						<form method="POST" action="?/addItem" use:enhance={changes.submit(justAdded)}>
							<input type="hidden" name="bought" value="1" />
							<input type="hidden" name="requestId" value={b.requestId} />
							<input type="hidden" name="name" value={b.name} />
							<input type="hidden" name="quantity" value={b.quantity} />
							<input type="hidden" name="unit" value={b.unit} />
							<button class="pc-iconbtn is-sm plus" aria-label="Put away {b.name}"><Plus size={18} aria-hidden="true" /></button>
						</form>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
	{#if again.length && !typing}
		<section aria-labelledby="again-h">
			<h3 class="pc-caption" id="again-h">Same as last time</h3>
			<ul class="pc-card is-flush pc-list">
				{#each again as p (p.foodKey)}
					<li class="pc-row">
						<span class="pc-row__body"><span class="pc-row__title">{capital(p.name)}</span><span class="pc-row__meta">{capital(amountText(p))} · {placeLabel(p.location)}</span></span>
						<form method="POST" action="?/addItem" use:enhance={changes.submit(justAdded)}>
							{@render asBefore(p)}
							<button class="pc-iconbtn is-sm plus" aria-label="Add {p.name} again"><Plus size={18} aria-hidden="true" /></button>
						</form>
					</li>
				{/each}
			</ul>
		</section>
	{/if}
	<details class="one" bind:open={oneOpen}>
		<summary>One item with a date or a price</summary>
		<form class="composer" method="POST" action="?/addItem" bind:this={oneForm} {@attach keepTyping('pantry-item')} use:enhance={oneItem.submit((changed) => { justAdded(changed); oneForm?.reset(); })}>
			<input type="hidden" name="requestId" value={data.requestId} />
			<div class="pc-fields">
				<label class="pc-field"><span>Name</span><input name="name" maxlength="80" autocomplete="off" defaultValue={single?.name ?? ''} /></label>
				<label class="pc-field"><span>Barcode</span><input name="barcode" inputmode="numeric" autocomplete="off" placeholder="Instead of a name" defaultValue={single?.barcode ?? ''} /></label>
				<label class="pc-field"><span>Amount</span><input class="pc-num" name="quantity" inputmode="decimal" autocomplete="off" placeholder="Blank if not known" defaultValue={single?.quantity ?? ''} /></label>
				<label class="pc-field"><span>Unit</span><input name="unit" maxlength="20" autocomplete="off" placeholder="g, can, …" defaultValue={single?.unit ?? ''} /></label>
				<label class="pc-field"><span>Use by</span><input name="expiresOn" type="date" defaultValue={single?.expiresOn ?? ''} /></label>
				<label class="pc-field"><span>Price paid ($)</span><input class="pc-num" name="price" inputmode="decimal" autocomplete="off" placeholder="Optional" defaultValue={single?.price ?? ''} /></label>
			</div>
			<div class="pc-seg" role="group" aria-label="Kept in">
				<label><input type="radio" name="location" value="" defaultChecked={!single?.location} />Last place</label>
				{#each places as place (place.id)}
					<label><input type="radio" name="location" value={place.id} defaultChecked={single?.location === place.id} />{place.label}</label>
				{/each}
			</div>
			{#if oneItem.problem ?? (single && form?.message)}<p class="error" role="alert">{oneItem.problem ?? form?.message}</p>{/if}
			<button class="pc-btn pc-btn--lg">Add item</button>
		</form>
	</details>
</Sheet>

<style>
	.gone a.pc-row__body {
		align-content: center;
		min-height: 44px;
	}
	.tools {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.count {
		min-width: 20px;
		padding: 0 6px;
		border-radius: var(--radius-full);
		background: var(--surface-3);
		font-size: 12px;
		text-align: center;
	}
	.none {
		padding-top: var(--space-5);
		text-align: center;
	}
	.pc-empty {
		margin-top: var(--space-5);
	}
	.pc-shelf.whole {
		flex-wrap: wrap;
		overflow: visible;
	}
	.dishes {
		margin-top: var(--space-4);
	}
	.gone {
		margin-top: var(--space-6);
		padding-block: 0;
	}
	summary {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-height: 52px;
		font-weight: 600;
	}
	.gone summary .pc-num {
		color: var(--ink-3);
		font-size: 13px;
	}
	.gone .pc-row {
		min-height: 52px;
		padding: var(--space-1) 0;
	}
	.gone a {
		color: inherit;
		text-decoration: none;
	}
	.staples {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.add-staple {
		min-height: 48px;
	}
	.add-staple input {
		text-align: start;
		font-size: 16px;
	}
	.facts {
		padding-top: 0;
	}
	.batch {
		padding-block: 0;
	}
	.batch[open] {
		padding-bottom: var(--space-4);
	}
	.over {
		display: grid;
		gap: var(--space-3);
	}
	.over button {
		width: 100%;
	}
	.more {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.pc-footnote a {
		color: inherit;
	}
	.named,
	.composer {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-3);
	}
	.typed span,
	.pc-caption {
		display: block;
		margin-bottom: var(--space-2);
	}
	.typed span {
		color: var(--ink-2);
		font-size: 14px;
		font-weight: 600;
	}
	textarea {
		display: block;
		width: 100%;
		padding: var(--space-3) var(--space-4);
		border: 0;
		border-radius: var(--radius-md);
		background: var(--surface);
		box-shadow: inset 0 0 0 1px var(--line);
		color: inherit;
		font: inherit;
		font-size: 16px;
		line-height: 24px;
		field-sizing: content;
		min-height: calc(72px + 2 * var(--space-3));
		resize: vertical;
	}
	.plus {
		background: var(--surface-2);
	}
	fieldset.pc-labelled {
		margin: 0;
		padding: 0;
		border: 0;
		min-width: 0;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
</style>
