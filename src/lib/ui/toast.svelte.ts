/** App-wide toasts. One at a time; a new toast replaces the current one. */
type Toast = {
	id: number;
	message: string;
	action?: { label: string; run: () => void };
};

let next = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

export const toast = $state<{ current: Toast | null }>({ current: null });

export function showToast(message: string, action?: Toast['action']) {
	clearTimeout(timer);
	toast.current = { id: ++next, message, action };
	timer = setTimeout(dismissToast, action ? 8000 : 4000);
}

export function dismissToast() {
	clearTimeout(timer);
	toast.current = null;
}
