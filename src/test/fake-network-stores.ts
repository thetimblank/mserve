/**
 * Stand-ins for `useServers` and `useNetworks` that hold their lists in memory
 * and re-render on change. A test mocks the two modules with these hooks.
 */
import React from 'react';

import type { Server } from '@/data/servers';
import type { ManagedNetwork } from '@/lib/network-schema';

const state = {
	servers: [] as Server[],
	networks: [] as ManagedNetwork[],
	serversReady: true,
	networksReady: true,
};
const listeners = new Set<() => void>();
let version = 0;

export const setFakeStores = (next: Partial<typeof state>) => {
	Object.assign(state, next);
	version += 1;
	listeners.forEach((listener) => listener());
};

export const fakeStores = state;

export const resetFakeStores = () =>
	setFakeStores({ servers: [], networks: [], serversReady: true, networksReady: true });

const useStore = () =>
	React.useSyncExternalStore(
		(listener) => {
			listeners.add(listener);
			return () => listeners.delete(listener);
		},
		() => version,
	);

const updateServer = (id: string, patch: Partial<Server>) =>
	setFakeStores({ servers: state.servers.map((server) => (server.id === id ? { ...server, ...patch } : server)) });
const addNetwork = (network: ManagedNetwork) => {
	setFakeStores({ networks: [...state.networks, network] });
	return network.id;
};
const updateNetwork = (id: string, update: (network: ManagedNetwork) => ManagedNetwork) =>
	setFakeStores({ networks: state.networks.map((network) => (network.id === id ? update(network) : network)) });
const removeNetwork = (id: string) =>
	setFakeStores({ networks: state.networks.filter((network) => network.id !== id) });
const noop = () => undefined;

export const useFakeServers = () => {
	useStore();
	return {
		servers: state.servers,
		isReady: state.serversReady,
		updateServer,
		setServerStatus: noop,
		updateServerStats: noop,
	};
};

export const useFakeNetworks = () => {
	useStore();
	return { networks: state.networks, isReady: state.networksReady, addNetwork, updateNetwork, removeNetwork };
};
