/** App-wide toasts. One at a time; a new toast replaces the current one. */
type Toast = {
	id: number;
	message: string;
	/** `back`: where the keyboard goes on from once the toast that took it is gone. */
	action?: { label: string; run: () => unknown; back?: () => HTMLElement | null | undefined };
};

let next = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

export const toast = $state<{ current: Toast | null }>({ current: null });

export function showToast(message: string, action?: Toast['action']) {
	clearTimeout(timer);
	toast.current = { id: ++next, message, action };
	resumeToast();
}

/** A toast waits while the keyboard is on its button. */
export const holdToast = () => clearTimeout(timer);
export function resumeToast() {
	clearTimeout(timer);
	if (toast.current) timer = setTimeout(dismissToast, toast.current.action ? 8000 : 4000);
}

export function dismissToast() {
	clearTimeout(timer);
	toast.current = null;
}
