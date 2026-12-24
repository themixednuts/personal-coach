import { error, fail } from '@sveltejs/kit';
import { Effect } from 'effect';
import { isoDay } from '#lib/dates.js';
import { invokeAction, owner } from '#lib/actions/handlers.server.js';
import { requestIdOf } from '#lib/server/effect/form.js';
import { runAction, runLoad } from '#lib/server/effect/sveltekit.js';
import { autoAssignPreview, budgetRead, budgetWrite } from '#lib/server/money/api.js';
import {
	AutoAssignPreview,
	autoAssignStrategies,
	MonthActivity,
	MonthPlan,
	targetKinds,
	targetModes,
	Targets,
	weekdays
} from '#lib/server/money/contracts.js';
import {
	failed,
	failureOf,
	field,
	invalid,
	isDay,
	isMonth,
	keyOf,
	positiveAmount,
	revisionOf,
	writeForm
} from '#lib/server/money/forms.js';
import { requestIds, withBudget } from '#lib/server/money/view.js';
import { segment } from '#lib/server/effect/http.js';
import { toMilliunits } from '#lib/money.js';
import type { Actions, PageServerLoad } from './$types.js';

/**
 * Money › Plan (StFinSample): Ready to Assign, envelopes and targets for a month, live from the
 * budget. Writes (assign, move, auto-assign, targets, categories) go through coach-server's
 * outbox with the revision they were prepared against. Cash entries wait here until the owner
 * picks their details.
 */
export const load: PageServerLoad = async (event) => {
	const { url, setHeaders } = event;
	setHeaders({ 'cache-control': 'private, no-store' });
	const asked = url.searchParams.get('month');
	if (asked && !isMonth(asked)) error(404, 'Month not found.');
	const view = await runLoad(
		event,
		withBudget((summary) => {
			const month = asked ?? summary.currentMonth ?? 'current';
			return {
				plan: budgetRead(`months/${month}`, MonthPlan),
				targets: budgetRead('targets', Targets),
				activity: budgetRead(`months/${month}/activity?perCategoryLimit=5`, MonthActivity)
			};
		}, url.searchParams.has('refresh'))
	);
	return {
		view,
		categoryId: url.searchParams.get('category'),
		today: isoDay(Date.now()),
		requestIds: requestIds(
			'assign',
			'move',
			'auto',
			'target',
			'snooze',
			'end',
			'category',
			'group',
			'expense'
		)
	};
};

const monthOf = (data: FormData) => {
	const month = field(data, 'month');
	return isMonth(month) ? month : null;
};

export const actions: Actions = {
	/** Sets a category's Assigned figure (before and after, so a replay can't double it). */
	assign: async (event) => {
		const data = await event.request.formData();
		const form = `assign:${field(data, 'categoryId')}`;
		const month = monthOf(data);
		const assigned = toMilliunits(field(data, 'assigned'));
		const previous = Number(field(data, 'previousAssigned'));
		if (!month || !field(data, 'categoryId') || !Number.isInteger(previous))
			return invalid(form, 'This form is out of date. Reload and try again.');
		if (assigned === null) return invalid(form, 'Enter an amount like 250.00.');
		if (assigned === previous) return invalid(form, 'That is already the amount assigned.');
		return writeForm(
			event,
			form,
			budgetWrite('POST', `months/${month}/assignments`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: {
					categoryId: field(data, 'categoryId'),
					assignedMilliunits: assigned,
					previousAssignedMilliunits: previous
				}
			}),
			{ data, done: 'Assigned.', back: `/money?month=${month}` }
		);
	},

	/** Moves money between categories, or to/from Ready to Assign ("rta"). */
	move: async (event) => {
		const data = await event.request.formData();
		// Covering an overspent category moves money into the one that's open.
		const form = `move:${field(data, 'shown') || field(data, 'from')}`;
		const month = monthOf(data);
		const amount = positiveAmount(data, 'amount');
		const from = field(data, 'from');
		const to = field(data, 'to');
		if (!month) return invalid(form, 'This form is out of date. Reload and try again.');
		if (!amount) return invalid(form, 'Enter an amount like 25.00.');
		if (!from) return invalid(form, 'Choose where the money comes from.');
		if (!to || from === to) return invalid(form, 'Choose where the money goes.');
		return writeForm(
			event,
			form,
			budgetWrite('POST', `months/${month}/moves`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: {
					fromCategoryId: from === 'rta' ? null : from,
					toCategoryId: to === 'rta' ? null : to,
					amountMilliunits: amount
				}
			}),
			{ data, done: 'Money moved.', back: `/money?month=${month}` }
		);
	},

	/** Shows what an auto-assign strategy would do; nothing changes. */
	preview: async (event) => {
		const data = await event.request.formData();
		const month = monthOf(data);
		const strategy = field(data, 'strategy');
		if (!month || !(autoAssignStrategies as readonly string[]).includes(strategy))
			return invalid('auto', 'Choose a way to assign.');
		const read = await runAction(event, autoAssignPreview(month, strategy, AutoAssignPreview), {
			failure: (problem) => ({ form: 'auto', message: problem.message })
		});
		if (failed(read)) return read;
		if (read.kind !== 'live') return fail(409, { form: 'auto', message: read.message });
		return { form: 'auto', preview: read.data, revision: read.revision };
	},

	/** Applies the strategy that was previewed, against the revision of the preview. */
	autoAssign: async (event) => {
		const data = await event.request.formData();
		const month = monthOf(data);
		const strategy = field(data, 'strategy');
		if (!month || !(autoAssignStrategies as readonly string[]).includes(strategy))
			return invalid('auto', 'Choose a way to assign.');
		return writeForm(
			event,
			'auto',
			budgetWrite('POST', `months/${month}/auto-assign`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { strategy }
			}),
			{ data, done: 'Assigned.', back: `/money?month=${month}` }
		);
	},

	/** Sets or replaces a category's target. */
	target: async (event) => {
		const data = await event.request.formData();
		const categoryId = field(data, 'categoryId');
		const form = `target:${categoryId}`;
		const month = monthOf(data);
		const kind = field(data, 'kind');
		if (!month || !categoryId)
			return invalid(form, 'This form is out of date. Reload and try again.');
		if (!(targetKinds as readonly string[]).includes(kind))
			return invalid(form, 'Choose a kind of target.');
		const body: Record<string, unknown> = { kind, effectiveMonth: month };
		if (kind !== 'credit-card-payment') {
			const amount = positiveAmount(data, 'amount');
			if (!amount) return invalid(form, 'Enter the target amount.');
			body.amountMilliunits = amount;
		}
		if (kind === 'weekly') {
			const day = field(data, 'weekday');
			if (!(weekdays as readonly string[]).includes(day)) return invalid(form, 'Choose a day.');
			body.weeklyWeekday = day;
		}
		if (kind === 'yearly' || kind === 'custom') {
			const due = field(data, 'dueMonth');
			if (!isMonth(due)) return invalid(form, 'Choose the month it is due.');
			body.dueMonth = due;
		}
		if (kind === 'custom') {
			const mode = field(data, 'mode');
			if (!(targetModes as readonly string[]).includes(mode))
				return invalid(form, 'Choose how to fund it.');
			body.mode = mode;
		}
		return writeForm(
			event,
			form,
			budgetWrite('PUT', `categories/${segment(categoryId)}/target`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body
			}),
			{ data, done: 'Target saved.', back: `/money?month=${month}` }
		);
	},

	snooze: async (event) => {
		const data = await event.request.formData();
		const targetId = field(data, 'targetId');
		const month = monthOf(data);
		if (!targetId || !month)
			return invalid(`target:${field(data, 'categoryId')}`, 'Reload and try again.');
		return writeForm(
			event,
			`target:${field(data, 'categoryId')}`,
			budgetWrite('POST', `targets/${segment(targetId)}/snooze`, {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { month }
			}),
			{ data, done: 'Target snoozed this month.', back: `/money?month=${month}` }
		);
	},

	endTarget: async (event) => {
		const data = await event.request.formData();
		const targetId = field(data, 'targetId');
		if (!targetId) return invalid(`target:${field(data, 'categoryId')}`, 'Reload and try again.');
		return writeForm(
			event,
			`target:${field(data, 'categoryId')}`,
			budgetWrite('DELETE', `targets/${segment(targetId)}`, {
				requestId: keyOf(data),
				revision: revisionOf(data)
			}),
			{ data, done: 'Target removed.', back: `/money?month=${field(data, 'month')}` }
		);
	},

	addCategory: async (event) => {
		const data = await event.request.formData();
		const groupId = field(data, 'groupId');
		const name = field(data, 'name').slice(0, 80);
		if (!groupId) return invalid('category', 'Choose a group.');
		if (!name) return invalid('category', 'Name the category.');
		return writeForm(
			event,
			'category',
			budgetWrite('POST', 'categories', {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { groupId, name }
			}),
			{ data, done: 'Category added.', back: '/money' }
		);
	},

	addGroup: async (event) => {
		const data = await event.request.formData();
		const name = field(data, 'name').slice(0, 80);
		if (!name) return invalid('group', 'Name the group.');
		return writeForm(
			event,
			'group',
			budgetWrite('POST', 'category-groups', {
				requestId: keyOf(data),
				revision: revisionOf(data),
				body: { name }
			}),
			{ data, done: 'Group added.', back: '/money' }
		);
	},

	/** A cash expense ("$6.40 coffee"): kept here until the owner picks account, payee, category. */
	expense: async (event) => {
		const form = await event.request.formData();
		const amount = field(form, 'amount').replace(/[$,\s]/g, '');
		const what = field(form, 'what').slice(0, 120);
		const spentOn = field(form, 'spentOn');
		if (!/^\d{1,7}(\.\d{1,2})?$/.test(amount) || Number(amount) <= 0)
			return fail(422, {
				form: 'expense',
				message: 'Enter an amount like 6.40.',
				expense: { amount, what, spentOn }
			});
		if (spentOn && !isDay(spentOn))
			return fail(422, {
				form: 'expense',
				message: 'Choose the day it was spent.',
				expense: { amount, what, spentOn }
			});
		const cents = Math.round(Number(amount) * 100);
		const saved = invokeAction(
			'add_cash_entry',
			{
				amountCents: cents,
				...(what ? { memo: what } : {}),
				...(spentOn ? { spentOn } : {}),
				...requestIdOf(form)
			},
			{ context: owner }
		);
		return runAction(
			event,
			Effect.map(saved, (result) => ({
				ok: true as const,
				message: String(result.message ?? 'Saved.')
			})),
			{
				redirectTo: () => '/money/sync#details-h',
				failure: (problem) => ({
					...failureOf('expense', form, problem),
					expense: { amount, what, spentOn }
				})
			}
		);
	}
};
