/**
 * The five tabs (Today, Train, Food, Money, Career) and the areas schedule sources send.
 * Presentation only: labels, links, icons and the mapping to the stored preference ids.
 */
import { Apple, Briefcase, CalendarDays, Dumbbell, Wallet } from '@lucide/svelte';

export type TabId = 'today' | 'train' | 'food' | 'money' | 'career';
export type Tab = { id: TabId; label: string; href: string; icon: typeof Apple };

export const allTabs: Tab[] = [
	{ id: 'today', label: 'Today', href: '/', icon: CalendarDays },
	{ id: 'train', label: 'Train', href: '/train', icon: Dumbbell },
	{ id: 'food', label: 'Food', href: '/food', icon: Apple },
	{ id: 'money', label: 'Money', href: '/money', icon: Wallet },
	{ id: 'career', label: 'Career', href: '/career', icon: Briefcase }
];
export const tabIds = allTabs.map((t) => t.id);
export const defaultTabOrder: TabId[] = ['today', 'train', 'food', 'money', 'career'];
export const tabById = (id: string) => allTabs.find((t) => t.id === id);

/** Sub-tabs inside an area. */
export const subTabs: Partial<Record<TabId, { label: string; href: string }[]>> = {
	train: [
		{ label: 'Plan', href: '/train' },
		{ label: 'Body', href: '/train/body' },
		{ label: 'Health', href: '/train/health' },
		{ label: 'History', href: '/train/history' }
	],
	food: [
		{ label: 'Diary', href: '/food' },
		{ label: 'Cook', href: '/food/cook' },
		{ label: 'Dinners', href: '/food/dinners' },
		{ label: 'Pantry', href: '/food/pantry' }
	],
	money: [
		{ label: 'Plan', href: '/money' },
		{ label: 'Accounts', href: '/money/accounts' },
		{ label: 'Bills', href: '/money/bills' },
		{ label: 'Reports', href: '/money/reports' },
		{ label: 'Bank', href: '/money/bank' }
	]
};

/** Screens that open from Today and lead back to it. */
const todayPaths = ['/', '/week', '/tell'];

/** The tab a path belongs to; none for Settings, Goals and anything else outside the areas. */
export function lensFor(pathname: string): TabId | null {
	if (todayPaths.includes(pathname)) return 'today';
	const found = allTabs.find(
		(t) => t.id !== 'today' && (pathname === t.href || pathname.startsWith(`${t.href}/`))
	);
	return found?.id ?? null;
}

/**
 * `/v1/preferences` stores the tab order with its own area ids (`fitness`, `nutrition`,
 * `finance`, …). Food covers both `nutrition` and the older `kitchen`.
 */
const fromApi: Record<string, TabId> = {
	today: 'today',
	fitness: 'train',
	nutrition: 'food',
	kitchen: 'food',
	finance: 'money',
	career: 'career'
};
const toApi: Record<TabId, string> = {
	today: 'today',
	train: 'fitness',
	food: 'nutrition',
	money: 'finance',
	career: 'career'
};

/** The five tabs in the stored order; unknown or missing ones keep their default place. */
export function parseTabOrder(value: unknown): TabId[] | null {
	const list = Array.isArray(value) ? value : typeof value === 'string' ? value.split(',') : null;
	if (!list) return null;
	const ids = [
		...new Set(
			list
				.map((id) =>
					typeof id === 'string'
						? (fromApi[id] ?? (tabIds.includes(id as TabId) ? (id as TabId) : null))
						: null
				)
				.filter((id): id is TabId => !!id)
		)
	];
	if (!ids.length) return null;
	return [...ids, ...defaultTabOrder.filter((id) => !ids.includes(id))];
}

export const apiTabOrder = (order: TabId[]) => order.map((id) => toApi[id]);

/** Moves one tab left or right; null when it can't move. */
export function moveTab(order: TabId[], id: TabId, step: 1 | -1): TabId[] | null {
	const next = [...order];
	const from = next.indexOf(id);
	const to = from + step;
	if (from < 0 || to < 0 || to >= next.length) return null;
	[next[from], next[to]] = [next[to], next[from]];
	return next;
}

export type AreaMeta = { id: TabId | string; label: string; href: string | null; known: boolean };

/** Presentation for any area string a schedule source sends, including unknown future ones. */
export function areaMeta(area: string): AreaMeta {
	const id = fromApi[area === 'cooking' ? 'kitchen' : area];
	const found = id && id !== 'today' ? tabById(id) : null;
	if (found) return { id: found.id, label: found.label, href: found.href, known: true };
	const label = area.replace(/[-_]+/g, ' ').replace(/^\w/, (c) => c.toUpperCase());
	return { id: area, label, href: null, known: false };
}
