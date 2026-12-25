/** The one part of Node that the server's own code uses (server/zone.ts). */
declare module 'node:async_hooks' {
	export class AsyncLocalStorage<Store> {
		run<A>(store: Store, work: () => A): A;
		getStore(): Store | undefined;
	}
}
