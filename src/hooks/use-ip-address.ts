import * as React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { PUBLIC_IP_LOOKUP_STORAGE_KEY, readStoredJson, writeStoredString } from '@/lib/local-storage';

/** `null` while loading, `false` when the lookup failed or is turned off. */
export type IpAddressValue = string | null | false;

type IpCommand = 'get_public_ip' | 'get_local_ip' | 'get_default_gateway';

// One successful lookup per app session; a failure is retried on the next mount.
const pending = new Map<IpCommand, Promise<string | false>>();

/** Settings > Data & storage. Off means the lookup's website is never contacted. */
export const isPublicIpLookupEnabled = (): boolean => readStoredJson(PUBLIC_IP_LOOKUP_STORAGE_KEY) !== false;

export const setPublicIpLookupEnabled = (enabled: boolean): void =>
	writeStoredString(PUBLIC_IP_LOOKUP_STORAGE_KEY, JSON.stringify(enabled));

/** What to show in place of a public IP that is `false`. */
export const missingPublicIpText = () => (isPublicIpLookupEnabled() ? 'Unavailable' : 'Turned off in Settings');

const loadIpAddress = (command: IpCommand): Promise<string | false> => {
	// Checked first, so an address found earlier in the session isn't shown either.
	if (command === 'get_public_ip' && !isPublicIpLookupEnabled()) return Promise.resolve(false);
	let lookup = pending.get(command);
	if (!lookup) {
		lookup = invoke<string>(command)
			.then((ip) => ip || false)
			.catch(() => false as const)
			.then((ip) => {
				if (!ip) pending.delete(command);
				return ip;
			});
		pending.set(command, lookup);
	}
	return lookup;
};

const useIpAddress = (command: IpCommand): IpAddressValue => {
	const [ip, setIp] = React.useState<IpAddressValue>(null);

	React.useEffect(() => {
		let active = true;
		void loadIpAddress(command).then((value) => {
			if (active) setIp(value);
		});
		return () => {
			active = false;
		};
	}, [command]);

	return ip;
};

/** This machine's public IP (what players outside the network connect to). */
export const usePublicIp = () => useIpAddress('get_public_ip');

/** This machine's LAN IP. */
export const useLocalIp = () => useIpAddress('get_local_ip');

/** The IPv4 default gateway: on a home network, the router's admin address. */
export const useDefaultGateway = () => useIpAddress('get_default_gateway');
