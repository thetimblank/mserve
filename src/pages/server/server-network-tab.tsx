import React from 'react';
import { ArrowUpRight, Boxes, CircleCheck, Moon, Network, OctagonX, Plus, Users } from 'lucide-react';
import { Link, useNavigate } from 'react-router-dom';

import EmptyState from '@/components/empty-state';
import { Metric } from '@/components/metric';
import { StatusDot } from '@/components/server-status-dot';
import { Button } from '@/components/ui/button';
import { Card, CardContent } from '@/components/ui/card';
import {
	canStartStatus,
	canStopStatus,
	startActionLabel,
	stopActionLabel,
	useServers,
	type Server,
} from '@/data/servers';
import { useNetworks } from '@/data/networks';
import { useServerControls } from '@/hooks/use-server-controls';
import { getProviderDisplayName } from '@/lib/server-provider';
import { findProxyNetwork, getNetworkMemberRows, getPlayersLabel, type NetworkMemberRow } from './network-members';

/** Where "Open in Server Networks" and "Create a network" lead; the page selects `networkId` when given. */
const NETWORK_PAGE = '/network';

const MemberRow: React.FC<{ row: NetworkMemberRow }> = ({ row: { server, member, tryPosition } }) => {
	const controls = useServerControls(server);
	const { status } = server;
	const version = server.provider.minecraft_version;

	return (
		<li>
			<Card className='gap-0 py-0'>
				<CardContent className='flex flex-wrap items-center gap-x-6 gap-y-3 p-4'>
					<span className='flex size-9 shrink-0 items-center justify-center rounded-xl bg-muted'>
						<Boxes className='size-5' />
					</span>

					<div className='min-w-0 flex-1 basis-48'>
						<p className='truncate font-bold leading-tight'>{server.name}</p>
						<p className='truncate text-xs text-muted-foreground'>
							{getProviderDisplayName(server.provider.name)}
							{version ? ` · ${version}` : ''}
						</p>
					</div>

					<div className='flex w-28 flex-col gap-1'>
						<StatusDot status={status} />
						<span className='text-xs text-muted-foreground'>
							<Metric
								icon={Users}
								value={getPlayersLabel(server)}
							/>
						</span>
					</div>

					<div className='flex flex-wrap items-center gap-1.5'>
						<span className='rounded-md bg-muted px-2 py-0.5 font-mono text-xs'>
							{member.host}:{member.port}
						</span>
						{tryPosition !== null && (
							<span className='rounded-md bg-primary/10 px-2 py-0.5 text-xs text-primary'>
								In try list #{tryPosition}
							</span>
						)}
					</div>

					<div className='ml-auto flex items-center gap-2'>
						<Button variant='secondary' asChild>
							<Link to={`/servers/${encodeURIComponent(server.id)}`}>
								<ArrowUpRight /> Open
							</Link>
						</Button>
						{canStopStatus(status) ? (
							<Button variant='secondary' onClick={controls.stop} disabled={controls.isBusy}>
								<OctagonX /> {stopActionLabel(status)}
							</Button>
						) : canStartStatus(status) ? (
							<Button variant='secondary' onClick={controls.start} disabled={controls.isBusy}>
								{status === 'sleeping' ? <Moon /> : <CircleCheck />} {startActionLabel(status)}
							</Button>
						) : null}
					</div>
				</CardContent>
			</Card>
		</li>
	);
};

type Props = {
	/** The proxy server whose network is shown. */
	server: Server;
};

/**
 * The proxy's view of its network: one row per backend with live status and
 * open/start/stop. Membership editing stays on the Server Networks page.
 */
const ServerNetworkTab: React.FC<Props> = ({ server }) => {
	const { networks, isReady } = useNetworks();
	const { servers } = useServers();
	const navigate = useNavigate();

	const network = React.useMemo(() => findProxyNetwork(networks, server.id), [networks, server.id]);
	const rows = React.useMemo(() => (network ? getNetworkMemberRows(network, servers) : []), [network, servers]);

	// Don't flash the empty state while the saved networks are still loading.
	if (!isReady) return null;

	if (!network) {
		return (
			<EmptyState
				icon={<Network />}
				title="This proxy isn't part of a network yet"
				description='Create a network to wire backend servers behind this proxy, with ports and forwarding set up for you.'
				action={{ label: 'Create a network', icon: Plus, onClick: () => navigate(NETWORK_PAGE) }}
			/>
		);
	}

	return (
		<div className='flex flex-col gap-4'>
			<div className='flex flex-wrap items-center justify-between gap-3'>
				<div className='min-w-0'>
					<h2 className='truncate text-2xl font-bold'>{network.name}</h2>
					<p className='text-sm text-muted-foreground'>
						{rows.length} backend{rows.length === 1 ? '' : 's'}
					</p>
				</div>
				<Button variant='secondary' asChild>
					<Link to={NETWORK_PAGE} state={{ networkId: network.id }}>
						<Network /> Open in Server Networks
					</Link>
				</Button>
			</div>

			{rows.length === 0 ? (
				<EmptyState
					icon={<Boxes />}
					title='No backend servers yet'
					description='Add backends to this network on the Server Networks page.'
				/>
			) : (
				<ul className='flex flex-col gap-3'>
					{rows.map((row) => (
						<MemberRow key={row.server.id} row={row} />
					))}
				</ul>
			)}
		</div>
	);
};

export default ServerNetworkTab;
