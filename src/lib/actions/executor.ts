/**
 * `ActionExecutor` (tech-design-voice §2.5): how a page runs an action, whoever asked (the
 * capture sheet, voice, a WebMCP browser agent). Framework-independent: the transport, the
 * confirm dialog and the after-write effects are injected, so the rules are unit-tested.
 * On every call:
 * - the input is decoded with the action's schema before anything is sent;
 * - a write gets a `requestId` when the caller leaves it out;
 * - a `confirm` action shows the owner exactly what will change (and who asked), one dialog at
 *   a time in arrival order, and is sent (with `confirmed: true`) only after Confirm. Cancel
 *   sends nothing; a call left waiting 60 s answers `confirmation_busy`;
 * - an aborted call stops where it is.
 * The server applies the same rules again (`invokeAction`), so no caller can skip them.
 */
import { actions, decodeInput, type ActionName } from './catalog.js';

export type ActionReply = { ok: boolean; message?: string; code?: string; [key: string]: unknown };

/** The page's own context for an action: the recipe or lead on screen. */
export type ActionContext = { recipeId?: string; leadId?: string };

/** Who asked. Shown in the confirm dialog; never changes the rules. */
export type Origin = 'capture' | 'voice' | 'webmcp' | 'agentDraft';

export const originLabel: Record<Origin, string> = {
	capture: 'From the capture sheet',
	voice: 'From your voice',
	webmcp: 'Requested by a browser agent',
	agentDraft: 'Suggested by an agent'
};

/** What the confirm dialog shows: the exact effect, from the app's data, outside any agent's context. */
export type ConfirmRequest = { title: string; origin: string; lines: string[]; action: string };

export type ExecutorDeps = {
	/** Same-origin POST to `/api/actions/{name}`. */
	call: (
		name: string,
		body: { input: unknown; context: ActionContext; confirmed?: boolean },
		signal?: AbortSignal
	) => Promise<ActionReply>;
	/** Shows one dialog. Resolves true on Confirm, false on Cancel; rejects when `signal` aborts. */
	confirm: (request: ConfirmRequest, signal?: AbortSignal) => Promise<boolean>;
	/** After a write went through: refresh the page's data, show a toast with Undo when offered. */
	done: (reply: ActionReply) => void;
	newId: () => string;
	/** How long a confirm may wait behind another (default 60 s). */
	queueTimeoutMs?: number;
};

const stopIfAborted = (signal?: AbortSignal) => {
	if (signal?.aborted) throw signal.reason ?? new DOMException('Aborted', 'AbortError');
};

/** The confirm dialog for a `confirm` action, from a server preview of what it will touch. */
async function confirmation(
	name: ActionName,
	input: Record<string, unknown>,
	context: ActionContext,
	origin: Origin,
	deps: ExecutorDeps,
	signal?: AbortSignal
): Promise<ConfirmRequest | ActionReply> {
	const base = { origin: originLabel[origin], action: 'Confirm' };
	if (name === 'complete_recipe_cook') {
		const recipeId = (input.recipeId as string | undefined) ?? context.recipeId;
		const preview = await deps.call(
			'preview_recipe_cook',
			{
				input: { recipeId, ...(input.scale === undefined ? {} : { scale: input.scale }) },
				context
			},
			signal
		);
		if (!preview.ok) return preview;
		const pantry = (preview.pantry as { line: string; status: string }[] | undefined) ?? [];
		const taken = pantry.filter((p) => p.status === 'have' || p.status === 'short');
		return {
			...base,
			title: `I cooked ${String(preview.name)}`,
			lines: [
				...(typeof preview.scale === 'number' && preview.scale !== 1
					? [`Made: ${preview.scale} times the recipe`]
					: []),
				`Servings eaten: ${String(input.servingsEaten)}`,
				preview.canLogFood
					? 'Food diary: logs these servings.'
					: 'Food diary: not logged (no nutrition recorded).',
				input.deductPantry
					? `Pantry: takes out ${taken.length} matching items.`
					: 'Pantry: left as it was.',
				...(input.deductPantry ? taken.slice(0, 12).map((p) => `• ${p.line}`) : [])
			]
		};
	}
	if (name === 'shop_for_dinners') {
		const { foods, maxMinutes } = input as { foods: readonly string[]; maxMinutes?: number };
		const week = await deps.call(
			'get_dinners',
			{ input: maxMinutes === undefined ? {} : { maxMinutes }, context },
			signal
		);
		if (!week.ok) return week;
		type Food = { food: string; name: string; buy: string | null; listed: boolean };
		const all = [...(week.buy as Food[]), ...(week.check as Food[])];
		const added = all.filter((one) => foods.includes(one.food) && !one.listed);
		if (!added.length)
			return {
				ok: false,
				code: 'nothing_to_add',
				message: 'None of these are needed, or they are on the list already.',
				retryable: false
			};
		const days = week.days as { kind: string | null; dish: string | null }[];
		const cooks = days.flatMap(({ kind, dish }) => (kind === 'cook' && dish ? [dish] : []));
		return {
			...base,
			title: `Put ${added.length} ${added.length === 1 ? 'thing' : 'things'} on your shopping list`,
			lines: [
				...added.map((one) => `• ${one.name}${one.buy ? `, ${one.buy}` : ''}`),
				`The dinners stay as planned: ${cooks.join(', ')}.`
			]
		};
	}
	if (name === 'set_recipe_servings') {
		const { recipeId, servings } = input as { recipeId: string; servings: number | null };
		const recipe = await deps.call('preview_recipe_cook', { input: { recipeId }, context }, signal);
		if (!recipe.ok) return recipe;
		return {
			...base,
			title: servings
				? `${String(recipe.name)} feeds ${servings}`
				: `Forget how many ${String(recipe.name)} feeds`,
			lines: ['Leftovers and what a serving has are worked out from it.']
		};
	}
	return { ...base, title: actions[name].title, lines: [actions[name].description] };
}

export function createExecutor(deps: ExecutorDeps) {
	const queueTimeoutMs = deps.queueTimeoutMs ?? 60_000;
	// One confirm dialog at a time, in arrival order.
	let queue: Promise<unknown> = Promise.resolve();

	/** Waits for the dialogs ahead; false when the wait ran past the timeout. */
	function turn(signal?: AbortSignal) {
		const ahead = queue;
		let release!: () => void;
		const mine = new Promise<void>((resolve) => (release = resolve));
		queue = ahead.then(() => mine);
		const waited = new Promise<boolean>((resolve, reject) => {
			const timer = setTimeout(() => resolve(false), queueTimeoutMs);
			const onAbort = () => {
				clearTimeout(timer);
				reject(signal?.reason ?? new DOMException('Aborted', 'AbortError'));
			};
			signal?.addEventListener('abort', onAbort, { once: true });
			void ahead.then(() => {
				clearTimeout(timer);
				signal?.removeEventListener('abort', onAbort);
				resolve(true);
			});
		});
		return { waited, release };
	}

	return {
		async run(
			name: ActionName,
			raw: unknown,
			options: { origin: Origin; context?: ActionContext; signal?: AbortSignal }
		): Promise<ActionReply> {
			const { signal, origin } = options;
			const context = options.context ?? {};
			stopIfAborted(signal);
			const spec = actions[name];
			const decoded = decodeInput(name, raw);
			if (decoded._tag === 'Failure')
				return {
					ok: false,
					code: 'validation_error',
					message: 'The input does not match the action schema.',
					retryable: false
				};
			const input: Record<string, unknown> = { ...(decoded.value as Record<string, unknown>) };
			if (spec.tier !== 'read') input.requestId ??= deps.newId();
			let confirmed = false;
			if (spec.tier === 'confirm') {
				const request = await confirmation(name, input, context, origin, deps, signal);
				if ('ok' in request) return request;
				const { waited, release } = turn(signal);
				try {
					if (!(await waited))
						return {
							ok: false,
							code: 'confirmation_busy',
							message: 'Another confirmation is open.',
							retryable: true
						};
					stopIfAborted(signal);
					if (!(await deps.confirm(request, signal)))
						return {
							ok: false,
							code: 'cancelled',
							message: 'The owner cancelled.',
							retryable: false
						};
				} finally {
					release();
				}
				confirmed = true;
			}
			stopIfAborted(signal);
			const reply = await deps.call(
				name,
				{ input, context, ...(confirmed ? { confirmed } : {}) },
				signal
			);
			if (spec.tier !== 'read' && reply.ok) deps.done(reply);
			return reply;
		}
	};
}

export type Executor = ReturnType<typeof createExecutor>;
