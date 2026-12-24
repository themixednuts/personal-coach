<script lang="ts">
	import { enhance, type SubmitFunction } from '$app/forms';
	import { invalidate } from '$app/navigation';
	import { ChevronLeft, ChevronRight, Minus, Package, Plus, Refrigerator, ScanBarcode, Search, ShoppingCart, Snowflake, X } from '@lucide/svelte';
	import { monthDay, noon } from '#lib/dates.js';
	import type { PantryItem } from '#lib/server/pantry.js';
	import { capital, unitFor } from '#lib/text.js';
	import { postAction } from '#lib/ui/action.js';
	import BarcodeScanner from '#lib/ui/BarcodeScanner.svelte';
	import Sheet from '#lib/ui/Sheet.svelte';
	import { showToast } from '#lib/ui/toast.svelte.js';
	import type { PageProps } from './$types.js';

	/**
	 * Food · Pantry (StPantry): shelves of what is on hand (Use soon first, then by place), one
	 * item sheet to step or use up, Add to pantry, and the staples left out of suggestions.
	 * TODO(server): items have no category (Protein, Produce, …), so shelves follow the place.
	 */
	let { data, form }: PageProps = $props();

	const places = [
		{ id: 'fridge', label: 'Fridge', icon: Refrigerator },
		{ id: 'freezer', label: 'Freezer', icon: Snowflake },
		{ id: 'pantry', label: 'Pantry', icon: Package }
	] as const;
	const iconFor = (item: PantryItem) => places.find((p) => p.id === item.location)?.icon ?? Package;
	const measured = new Set(['g', 'kg', 'mg', 'ml', 'l', 'oz', 'lb', 'fl oz', 'cup', 'cups', 'tbsp', 'tsp']);
	const countable = (item: { quantity: number | null; unit: string }): item is { quantity: number; unit: string } => Number.isInteger(item.quantity) && !measured.has(item.unit.toLowerCase());
	const qty = (n: number) => new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 }).format(n);
	// "item", "each" (and the older "whole") are plain counts: "3", not "3 items".
	const bare = (unit: string) => unit === 'item' || unit === 'whole' || unit === 'each';
	const amount = (item: { quantity: number | null; unit: string }) =>
		item.quantity === null ? 'Some' : bare(item.unit)
			? qty(item.quantity)
			: `${qty(item.quantity)} ${measured.has(item.unit.toLowerCase()) || item.quantity === 1 || item.unit.endsWith('s') ? unitFor(item.quantity, item.unit) : `${item.unit}s`}`;

	const dayMs = 86_400_000;
	function expiry(on: string | null) {
		if (!on) return null;
		const days = Math.round((Date.parse(`${on}T00:00:00Z`) - Date.parse(`${data.today}T00:00:00Z`)) / dayMs);
		if (days < 0) return { text: 'Expired', soon: true };
		if (days === 0) return { text: 'Expires today', soon: true };
		if (days === 1) return { text: 'Expires tomorrow', soon: true };
		// "Use soon" is within 3 days (and anything expired).
		if (days <= 3) return { text: `Expires in ${days} days`, soon: true };
		if (days <= 5) return { text: `Expires in ${days} days`, soon: false };
		return { text: `Expires ${monthDay(noon(on))}`, soon: false };
	}

	// ---- Search (server-side without JavaScript, live with it) ----
	let typed = $state<string | null>(null);
	const query = $derived((typed ?? data.q).trim().toLowerCase());
	const shown = $derived((data.pantry ?? []).filter((i) => !query || i.name.toLowerCase().includes(query)));
	const shelves = $derived([
		{ id: 'soon', label: 'Use soon', items: shown.filter((i) => expiry(i.expiresOn)?.soon) },
		...places.map((p) => ({ id: p.id, label: p.label, items: shown.filter((i) => i.location === p.id) }))
	]);
	let mounted = $state(false);
	$effect(() => {
		mounted = true;
	});
	const scroll = (event: MouseEvent, step: 1 | -1) =>
		(event.currentTarget as HTMLElement).closest('section')?.querySelector('.pc-shelf')?.scrollBy({ left: step * 216 });

	// ---- One item sheet ----
	let picked = $state<string | null>(null);
	let itemOpen = $state(false);
	const item = $derived(data.pantry?.find((i) => i.id === (picked ?? data.item)) ?? null);
	function open(event: MouseEvent, id: string) {
		event.preventDefault();
		picked = id;
		itemOpen = true;
	}

	/** Stepping below one and "Used up" both remove the item, with Undo. */
	const change =
		(target: { id: string; name: string }): SubmitFunction =>
		() =>
			async ({ result, update }) => {
				await update({ reset: false });
				if (result.type !== 'success')
					return showToast(String((result as { data?: { message?: string } }).data?.message ?? "Couldn't update the item."));
				if (!result.data?.removed) return;
				itemOpen = false;
				showToast(`Removed ${capital(target.name)}.`, {
					label: 'Undo',
					run: async () => {
						await postAction('?/restore', { id: target.id });
						await invalidate('coach:kitchen');
					}
				});
			};

	// ---- Add ----
	let adding = $state(false);
	let addOpen = $state(false);
	let barcode = $state('');
	const draft = $derived(form?.add);
	// Quick unit chips fill the Unit field. It's cleared after a scan, so the product's own unit applies.
	const units = ['item', 'g', 'oz', 'lb', 'can', 'pack'];
	let unit = $derived(draft?.unit ?? 'item');
	const add: SubmitFunction = ({ formData }) => {
		adding = true;
		const name = String(formData.get('name') ?? '').trim();
		return async ({ result, update }) => {
			try {
				await update();
				if (result.type === 'success') {
					addOpen = false;
					barcode = '';
					const added = result.data?.added as { name?: string } | undefined;
					showToast(`Added ${capital(added?.name ?? name)}.`);
				}
			} finally {
				adding = false;
			}
		};
	};

	// ---- Staples ----
	const staplesSubmit: SubmitFunction = () => async ({ result, update }) => {
		// A 409 reloads the latest list; the message says why.
		await update();
		if (result.type === 'failure' && result.status === 409) await invalidate('coach:kitchen');
		if (result.type === 'failure') showToast(String((result.data?.staples as { message?: string } | undefined)?.message ?? "Couldn't save staples."));
	};
	const dollars = (cents: number) => `$${(cents / 100).toFixed(2)}`;
	const qtyText = (n: number) => new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 }).format(n);
</script>

<svelte:head><title>Pantry · Food</title></svelte:head>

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

	{#if data.pantry === null}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><Package size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Couldn't load the pantry</p>
			<p class="pc-empty__body">The pantry service didn't answer.</p>
			<div class="pc-actions"><a class="pc-btn" href="/food/pantry">Try again</a></div>
		</div>
	{:else if data.pantry.length === 0}
		<div class="pc-empty is-row">
			<span class="pc-empty__icon"><Package size={24} aria-hidden="true" /></span>
			<p class="pc-empty__title">Nothing in your pantry yet</p>
			<p class="pc-empty__body">Scan or add what you have. Cook ranks dishes by it.</p>
			<div class="pc-actions"><a class="pc-btn pc-btn--primary" href="#add-item">Add to pantry</a></div>
		</div>
	{:else if !shown.length}
		<p class="pc-section-note none" role="status">Nothing in your pantry matches “{query}”.</p>
	{:else}
		{#each shelves as shelf (shelf.id)}
			{#if shelf.items.length}
				<section aria-labelledby="{shelf.id}-h">
					<div class="pc-sh">
						<h2 class="pc-sh__title" id="{shelf.id}-h">{shelf.label}</h2>
						<span class="pc-sh__meta">{shelf.items.length}</span>
						{#if mounted && shelf.items.length > 3}
							<span class="shelf-nav">
								<button class="pc-iconbtn is-sm" onclick={(e) => scroll(e, -1)} aria-label="Scroll {shelf.label} back"><ChevronLeft size={18} aria-hidden="true" /></button>
								<button class="pc-iconbtn is-sm" onclick={(e) => scroll(e, 1)} aria-label="Scroll {shelf.label} on"><ChevronRight size={18} aria-hidden="true" /></button>
							</span>
						{/if}
					</div>
					<ul class="pc-shelf" aria-labelledby="{shelf.id}-h">
						{#each shelf.items as it (it.id)}
							{@const Icon = iconFor(it)}
							{@const exp = expiry(it.expiresOn)}
							<li>
								<a class="pc-product" href="?item={encodeURIComponent(it.id)}#pantry-item" onclick={(e) => open(e, it.id)}>
									<span class="pc-product__img">
										<Icon size={22} strokeWidth={1.7} aria-hidden="true" />
										{#if exp?.soon}<span class="pc-dot pc-dot--soon"></span>{/if}
									</span>
									<span class="pc-product__name" class:is-long={/\S{13}/.test(it.name)} title={capital(it.name)}>{capital(it.name)}</span>
									<span class="pc-product__qty">{amount(it)}{exp?.soon ? ` · ${exp.text.toLowerCase()}` : ''}</span>
								</a>
							</li>
						{/each}
					</ul>
				</section>
			{/if}
		{/each}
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

	<section aria-labelledby="shop-h">
		<div class="pc-sh"><h2 class="pc-sh__title" id="shop-h">Shopping list</h2><span class="pc-sh__meta">not available yet</span></div>
		<!-- TODO(server): no shopping list endpoint. -->
		<div class="pc-card shop">
			<span class="pc-thumb is-sm"><ShoppingCart size={20} aria-hidden="true" /></span>
			<p class="pc-callout">A dish's missing ingredients can't be saved to a list yet. Each dish shows what is missing and its known prices.</p>
		</div>
	</section>
	</div></div>
</div>

<Sheet id="pantry-item" title={item ? capital(item.name) : 'Item'} bind:open={itemOpen} initiallyOpen={!!data.item}>
	{#if item}
		{@const exp = expiry(item.expiresOn)}
		<dl class="pc-card is-flush">
			<div class="pc-row is-fact"><dt class="pc-row__meta">Amount</dt><dd>{amount(item)}</dd></div>
			<div class="pc-row is-fact"><dt class="pc-row__meta">Kept in</dt><dd>{places.find((p) => p.id === item.location)?.label}</dd></div>
			<div class="pc-row is-fact"><dt class="pc-row__meta">Expiry</dt><dd class:soon={exp?.soon}>{exp?.text ?? 'Not set'}</dd></div>
			<div class="pc-row is-fact">
				<dt class="pc-row__meta">Paid</dt>
				<dd>
					{#if item.price?.deletedAt}Removed{:else if item.price}{dollars(item.price.cents)} for {qtyText(item.price.amount)}
						{item.price.unit}{:else}Not recorded{/if}
				</dd>
			</div>
		</dl>
		{#if !item.price || item.price.deletedAt}
			<!-- Only a real price paid; it prices recipes that need this ingredient (Wave 2A). -->
			<form class="price-form" method="POST" action="?/price" use:enhance={change(item)}>
				<input type="hidden" name="id" value={item.id} />
				<input type="hidden" name="requestId" value={data.requestId} />
				<label class="pc-field">
					<span>Price paid ($)</span>
					<input class="pc-num" name="price" type="number" inputmode="decimal" min="0.01" step="0.01" required placeholder="1.29" />
				</label>
				<button class="pc-btn">Save price</button>
			</form>
			{#if form && 'price' in form && form.price?.message}<p class="error" role="alert">{form.price.message}</p>{/if}
		{/if}
		<div class="item-actions">
			{#if countable(item)}
				<form class="stepper" method="POST" action="?/step" use:enhance={change(item)}>
					<input type="hidden" name="id" value={item.id} />
					<input type="hidden" name="version" value={item.version} />
					<!-- The last one goes with Used up below, so the minus stops at one. -->
					<button class="pc-iconbtn" name="quantity" value={item.quantity - 1} disabled={item.quantity <= 1} aria-label="One less {item.name}">
						<Minus size={18} aria-hidden="true" />
					</button>
					<span class="count pc-num">{amount(item)}</span>
					<button class="pc-iconbtn" name="quantity" value={item.quantity + 1} aria-label="One more {item.name}"><Plus size={18} aria-hidden="true" /></button>
				</form>
			{/if}
			<form method="POST" action="?/remove" use:enhance={change(item)}>
				<input type="hidden" name="id" value={item.id} />
				<button class="pc-btn pc-btn--lg used">Used up</button>
			</form>
		</div>
	{:else}
		<p class="pc-callout">That item is no longer in the pantry.</p>
	{/if}
</Sheet>

<Sheet id="add-item" title="Add to pantry" bind:open={addOpen} initiallyOpen={!!draft}>
	<BarcodeScanner
		ondetect={(code) => {
			barcode = code;
			unit = '';
		}}
	/>
	<form class="composer" method="POST" action="?/addItem" use:enhance={add}>
		<input type="hidden" name="requestId" value={data.requestId} />
		<div class="pc-fields">
			<label class="pc-field">
				<span>Name</span>
				<input name="name" maxlength="120" autocomplete="off" placeholder={barcode ? 'Auto-filled from barcode' : 'Black beans'} value={draft?.name ?? ''} />
			</label>
			<label class="pc-field">
				<span>Barcode</span>
				<input name="barcode" inputmode="numeric" autocomplete="off" placeholder="Scan or type" value={barcode || draft?.barcode || ''} oninput={(e) => (barcode = e.currentTarget.value)} />
			</label>
			<label class="pc-field">
				<span>Amount</span>
				<input class="pc-num" name="quantity" type="number" inputmode="decimal" min="0" step="any" required value={draft?.quantity ?? '1'} />
			</label>
			<label class="pc-field">
				<span>Unit</span>
				<input name="unit" maxlength="20" autocomplete="off" placeholder={barcode ? 'From the product' : 'item'} bind:value={unit} />
			</label>
			<label class="pc-field">
				<span>Expires</span>
				<input name="expiresOn" type="date" value={draft?.expiresOn ?? ''} />
			</label>
			<label class="pc-field">
				<span>Price paid ($)</span>
				<input class="pc-num" name="price" type="number" inputmode="decimal" min="0.01" step="0.01" placeholder="Optional" value={draft?.price ?? ''} />
			</label>
		</div>
		{#if mounted}
			<div class="pc-chips" role="group" aria-label="Common units">
				{#each units as u (u)}
					<button type="button" class="pc-chip" aria-pressed={unit === u} onclick={() => (unit = u)}>{u}</button>
				{/each}
			</div>
		{/if}
		<fieldset class="pc-labelled">
			<legend>Kept in</legend>
			<div class="pc-seg">
				{#each places as place (place.id)}
					<label>
						<input type="radio" name="location" value={place.id} checked={(draft?.location ?? 'pantry') === place.id} />
						{place.label}
					</label>
				{/each}
			</div>
		</fieldset>
		{#if draft?.message}<p class="error" role="alert">{draft.message}</p>{/if}
		<button class="pc-btn pc-btn--lg pc-btn--primary" disabled={adding}>{adding ? 'Adding…' : 'Add'}</button>
	</form>
</Sheet>

<style>
	.price-form {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: end;
		gap: var(--space-2);
		margin-top: var(--space-3);
	}
	.shelf-nav {
		display: flex;
		gap: var(--space-2);
	}
	.pc-sh .pc-sh__meta {
		margin-left: auto;
	}
	.pc-sh .pc-sh__meta + .shelf-nav {
		margin-left: var(--space-2);
	}
	.none {
		padding-top: var(--space-5);
		text-align: center;
	}
	.pc-empty {
		margin-top: var(--space-5);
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
	.shop {
		display: flex;
		align-items: center;
		gap: var(--space-3);
	}
	dd {
		margin: 0;
		font-weight: 600;
	}
	dd.soon {
		color: var(--accent);
	}
	.item-actions {
		display: grid;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.stepper {
		display: flex;
		align-items: center;
		justify-content: space-between;
		padding: 4px;
		border-radius: var(--radius-full);
		background: var(--surface);
		box-shadow: var(--shadow-card);
	}
	.count {
		font-size: 18px;
		font-weight: 700;
	}
	.used {
		width: 100%;
		color: var(--accent);
	}
	.composer {
		display: grid;
		gap: var(--space-3);
	}
	fieldset.pc-labelled {
		margin: 0;
		padding: 0;
		border: 0;
	}
	.error {
		color: var(--danger);
		font-size: 13px;
		font-weight: 600;
	}
	@media (min-width: 60rem) {
		.shelf-nav {
			display: none;
		}
	}
</style>
