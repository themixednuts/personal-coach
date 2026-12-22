/**
 * WebMCP feature detection (tech design §5.2). Only a native `document.modelContext` counts: a
 * polyfill on a browser without an agent would register tools nobody can call. When this is
 * false the WebMCP runtime is never downloaded.
 */
export type ModelContextTool = {
	name: string;
	title?: string;
	description: string;
	inputSchema: Record<string, unknown>;
	outputSchema?: Record<string, unknown>;
	annotations?: {
		readOnlyHint?: boolean;
		consequentialHint?: boolean;
		untrustedContentHint?: boolean;
	};
	execute: (input: unknown, options?: { signal?: AbortSignal }) => Promise<unknown>;
};

export type ModelContext = {
	registerTool: (
		tool: ModelContextTool,
		options?: { signal?: AbortSignal }
	) => Promise<void> | void;
	waitForToolsUntil?: (ready: Promise<unknown>) => void;
};

export function modelContext(): ModelContext | null {
	if (typeof document === 'undefined' || typeof window === 'undefined' || !window.isSecureContext)
		return null;
	const context = (document as Document & { modelContext?: Partial<ModelContext> }).modelContext;
	return context && typeof context.registerTool === 'function' ? (context as ModelContext) : null;
}
