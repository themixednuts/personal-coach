/**
 * The iPhone widget: one script for the free app Scriptable, handed over as the file that app opens.
 * The script carries this coach's address and a key that can only read `/v1/glance`. The key goes
 * into that one answer and nowhere else; on the phone the script moves it to the Keychain.
 */
import { Effect } from 'effect';
import source from '#lib/widget/coach-widget.js?raw';
import { scriptName } from '#lib/widget/name.js';
import { createWidgetKey } from './devices.js';

/** The script as Scriptable's own export writes one. */
export function scriptFile(origin: string, key: string) {
	const fill = (text: string, slot: string, value: string) =>
		text.replace(`'${slot}'`, () => `'${value}'`);
	return JSON.stringify({
		always_run_in_app: false,
		icon: { color: 'orange', glyph: 'calendar-alt' },
		name: scriptName,
		script: fill(fill(source, '__ADDRESS__', origin), '__KEY__', key),
		share_sheet_inputs: []
	});
}

/** Each call makes another key. */
export const createWidgetScript = (origin: string) =>
	Effect.map(createWidgetKey, ({ token }) => scriptFile(origin, token));
