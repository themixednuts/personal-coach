/**
 * Copies text that is still on its way. Safari copies only while a press is being handled, so it is
 * handed the promise then, and fills it in later. Answers whether it was copied.
 */
export async function copySoon(text: Promise<string>) {
	try {
		const item = text.then((ready) => new Blob([ready], { type: 'text/plain' }));
		// Handled here too: a browser without the clipboard never looks at it.
		item.catch(() => {});
		await navigator.clipboard.write([new ClipboardItem({ 'text/plain': item })]);
		return true;
	} catch {
		return false;
	}
}
