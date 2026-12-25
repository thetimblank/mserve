/** The first run: makes the record for this proxy, taking over what its config already says. */
import React from 'react';
import { Loader2, Network, TriangleAlert } from 'lucide-react';

import { HelpButton } from '@/components/help/help-button';
import { Button } from '@/components/ui/button';
import type { Server } from '@/data/servers';
import { useNetworkSync } from '@/data/network-sync';
import { readOptionalManagedFile, readServerNetworkFile } from '@/lib/network-config-files';
import {
	createProxyNetwork,
	findConfiguredBackends,
	getAddEligibility,
	type ConfiguredBackend,
} from '@/lib/network/membership';
import { readBackendAddress, readBackendFiles } from '@/lib/network/plan';
import {
	PROXY_CONFIG_FILES,
	PROXY_DEFAULT_PORTS,
	readProxyConfig,
	type ProxyKind,
} from '@/lib/network/proxy-config';
import { FORWARDING_SECRET_FILE, type ManagedNetwork } from '@/lib/network-schema';
import { getErrorMessage } from '@/lib/utils';

type Found = { port: number; secret: string | null; backends: ConfiguredBackend[] };

const readExisting = async (
	proxy: Server,
	proxyKind: ProxyKind,
	networks: ManagedNetwork[],
	servers: Server[],
): Promise<Found> => {
	const config = readProxyConfig(
		proxyKind,
		await readOptionalManagedFile(proxy.directory, PROXY_CONFIG_FILES[proxyKind]),
	);
	const secret =
		proxyKind === 'velocity'
			? ((await readServerNetworkFile(proxy.directory, FORWARDING_SECRET_FILE)).content ?? null)
			: null;

	const eligible = servers.filter(
		(server) => server.id !== proxy.id && getAddEligibility(server, networks, servers).eligible,
	);
	const candidates = await Promise.all(
		eligible.map(async (server) => {
			try {
				return { server, ...readBackendAddress(await readBackendFiles(server), server) };
			} catch {
				// A server whose files can't be read isn't taken over; it can be added by hand.
				return { server, port: null, serverIp: '' };
			}
		}),
	);

	return {
		port: config.port ?? proxy.telemetry_port ?? PROXY_DEFAULT_PORTS[proxyKind],
		secret,
		backends: findConfiguredBackends(proxyKind, config, candidates),
	};
};

type Props = {
	proxy: Server;
	proxyKind: ProxyKind;
	networks: ManagedNetwork[];
	servers: Server[];
};

export const SetupPanel: React.FC<Props> = ({ proxy, proxyKind, networks, servers }) => {
	const { createNetwork } = useNetworkSync();
	const [found, setFound] = React.useState<Found | null>(null);
	const [error, setError] = React.useState<string | null>(null);
	const [attempt, setAttempt] = React.useState(0);
	const latestRef = React.useRef({ proxy, networks, servers });
	latestRef.current = { proxy, networks, servers };
	const serverKey = servers.map((server) => `${server.id} ${server.directory}`).join('\n');
	const file = PROXY_CONFIG_FILES[proxyKind];

	React.useEffect(() => {
		let active = true;
		setFound(null);
		setError(null);
		const latest = latestRef.current;
		readExisting(latest.proxy, proxyKind, latest.networks, latest.servers).then(
			(next) => active && setFound(next),
			(caught) => active && setError(getErrorMessage(caught, `Could not read ${file}.`)),
		);
		return () => {
			active = false;
		};
	}, [proxy.id, proxyKind, serverKey, attempt, file]);

	const setUp = () => {
		if (!found) return;
		// A failed write stays visible on the tab, with a retry.
		void createNetwork(createProxyNetwork(proxy, found, found.backends)).catch(() => undefined);
	};

	return (
		<div className='mx-auto flex max-w-xl flex-col items-center gap-4 rounded-xl border-2 border-dashed p-8 text-center'>
			<span className='flex size-12 items-center justify-center rounded-xl bg-muted'>
				<Network className='size-6' />
			</span>
			<div className='space-y-1'>
				<h2 className='flex items-center justify-center gap-2 text-xl font-bold'>
					Set up a network
					<HelpButton topic='networks' />
				</h2>
				<p className='text-sm text-muted-foreground'>
					Put your servers behind {proxy.name} so players join one address and move between them. mserve
					keeps {file} and each server&apos;s settings in step with what you choose here.
				</p>
			</div>

			{error ? (
				<>
					<p className='flex gap-2 text-left text-sm text-destructive'>
						<TriangleAlert className='mt-0.5 size-4 shrink-0' /> {error}
					</p>
					<Button variant='secondary' onClick={() => setAttempt((value) => value + 1)}>
						Try again
					</Button>
				</>
			) : found ? (
				<>
					<p className='text-sm'>
						Players will join on port <span className='font-mono font-semibold'>{found.port}</span>.
					</p>
					{found.backends.length > 0 && (
						<div className='w-full rounded-lg border-2 p-3 text-left text-sm'>
							<p className='font-semibold'>Already in {file}, and brought along:</p>
							<ul className='mt-1 list-disc pl-5'>
								{found.backends.map((backend) => (
									<li key={backend.server.id}>
										{backend.server.name} (port {backend.port})
									</li>
								))}
							</ul>
							<p className='mt-2 text-muted-foreground'>
								Setting up turns their online-mode off, limits them to this computer and sets up player
								forwarding.
							</p>
						</div>
					)}
					<Button onClick={setUp}>
						<Network /> Set up network
					</Button>
				</>
			) : (
				<p className='flex items-center gap-2 text-sm text-muted-foreground'>
					<Loader2 className='size-4 animate-spin' /> Reading {file}...
				</p>
			)}
		</div>
	);
};
