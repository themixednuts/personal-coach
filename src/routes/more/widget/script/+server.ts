import { Effect } from 'effect';
import { runEndpoint } from '#lib/server/effect/sveltekit.js';
import { createWidgetScript } from '#lib/server/widget.js';
import { scriptName } from '#lib/widget/name.js';
import type { RequestHandler } from './$types.js';

/**
 * The widget as a file, with a new key in it. The page hands it to the share sheet; without
 * JavaScript, or in a browser that can't share it, the form saves it.
 */
export const POST: RequestHandler = (event) =>
	runEndpoint(
		event,
		Effect.map(
			createWidgetScript(event.url.origin),
			(file) =>
				new Response(file, {
					headers: {
						'content-type': 'application/octet-stream',
						'content-disposition': `attachment; filename="${scriptName}.scriptable"`,
						'cache-control': 'private, no-store'
					}
				})
		)
	);
