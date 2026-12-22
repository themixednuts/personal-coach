/**
 * The WebMCP runtime, loaded only when `document.modelContext` exists: registers the adapter's
 * tools on the browser executor until the caller's signal aborts.
 */
import type { ActionName } from '#lib/actions/catalog.js';
import { executor } from '#lib/actions/browser.js';
import type { ActionContext } from '#lib/actions/executor.js';
import { buildTools } from './adapter.js';
import type { ModelContext } from './detect.js';

export async function register(
	target: ModelContext,
	names: readonly ActionName[],
	context: ActionContext,
	signal: AbortSignal
) {
	await Promise.all(
		buildTools(names, context, executor).map((tool) => target.registerTool(tool, { signal }))
	);
}
