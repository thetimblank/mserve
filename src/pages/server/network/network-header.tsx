/** Where players join, how many are on, and the controls for the whole network. */
import React from 'react';
import { Check, CircleCheck, Copy, Loader2, OctagonX, RotateCcw, Users } from 'lucide-react';

import { Metric } from '@/components/metric';
import { Button } from '@/components/ui/button';
import { canStartStatus, canStopStatus, type Server } from '@/data/servers';
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard';
import { useLocalIp } from '@/hooks/use-ip-address';
import type { ManagedNetwork } from '@/lib/network-schema';
import { useNetworkOrchestration } from '@/pages/network/use-network-orchestration';

const Address: React.FC<{ label: string; value: string }> = ({ label, value }) => {
	const { copied, copy } = useCopyToClipboard();
	return (
		<div className='flex items-center gap-2'>
			<span className='w-40 shrink-0 text-xs text-muted-foreground'>{label}</span>
			<span className='rounded-md bg-muted px-2 py-0.5 font-mono text-sm'>{value}</span>
			<Button
				variant='ghost'
				size='icon'
				aria-label={`Copy ${value}`}
				onClick={() => void copy(value)}>
				{copied ? <Check /> : <Copy />}
			</Button>
		</div>
	);
};

/** Players on the proxy, which counts them all; else the sum over its backends. */
const totalPlayers = (proxy: Server, backends: Server[]) => {
	const online = (server: Server) => Math.max(0, Number(server.stats.players_online) || 0);
	if (proxy.status === 'online') return online(proxy);
	return backends.filter((server) => server.status === 'online').reduce((total, server) => total + online(server), 0);
};

type Props = {
	network: ManagedNetwork;
	proxy: Server;
	backends: Server[];
	servers: Server[];
	/** Files are being written: nothing may start on half of them. */
	saving: boolean;
};

export const NetworkHeader: React.FC<Props> = ({ network, proxy, backends, servers, saving }) => {
	const { busy, progress, startNetwork, stopNetwork, restartNetwork } = useNetworkOrchestration(network, servers);
	const localIp = useLocalIp();
	const all = [proxy, ...backends];
	const online = all.filter((server) => server.status === 'online').length;
	const current = servers.find((server) => server.id === progress?.currentServerId);
	const verb = progress?.action === 'stop' ? 'Stopping' : progress?.action === 'restart' ? 'Restarting' : 'Starting';

	return (
		<div className='flex flex-col gap-3 rounded-xl border-2 bg-card p-4'>
			<div className='flex flex-wrap items-start justify-between gap-4'>
				<div className='flex flex-col gap-1'>
					<Address label='Players join (this computer)' value={`localhost:${network.basePort}`} />
					{localIp && <Address label='Same Wi-Fi or LAN' value={`${localIp}:${network.basePort}`} />}
				</div>
				<div className='flex flex-col items-end gap-1 text-sm'>
					<span className='font-semibold'>
						{online}/{all.length} servers online
					</span>
					<span className='text-muted-foreground'>
						<Metric icon={Users} value={`${totalPlayers(proxy, backends)} players`} />
					</span>
				</div>
			</div>

			<div className='flex flex-wrap items-center gap-2'>
				<Button
					onClick={() => void startNetwork('staged')}
					disabled={busy || saving || !all.some((server) => canStartStatus(server.status))}>
					<CircleCheck /> Start all
				</Button>
				<Button
					variant='secondary'
					onClick={() => void stopNetwork('staged')}
					disabled={busy || !all.some((server) => canStopStatus(server.status))}>
					<OctagonX /> Stop all
				</Button>
				<Button
					variant='secondary'
					onClick={() => void restartNetwork('staged')}
					disabled={busy || saving || !all.some((server) => canStopStatus(server.status))}>
					<RotateCcw /> Restart all
				</Button>
				{busy && progress && (
					<span role='status' className='flex items-center gap-2 text-sm text-muted-foreground'>
						<Loader2 className='size-4 animate-spin' />
						{verb} {current?.name ?? 'the backend servers'}... ({online}/{all.length} online)
					</span>
				)}
			</div>
		</div>
	);
};
