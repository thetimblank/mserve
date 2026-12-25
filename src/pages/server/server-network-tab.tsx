import React from 'react';
import { Boxes, Loader2, Plus } from 'lucide-react';

import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import EmptyState from '@/components/empty-state';
import { HelpButton } from '@/components/help/help-button';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { useNetworkSync } from '@/data/network-sync';
import { useNetworks } from '@/data/networks';
import { useServers, type Server } from '@/data/servers';
import {
	removeMembers,
	reorderMembers,
	setMemberInTry,
	addMember,
	type NewMember,
} from '@/lib/network/membership';
import { PROXY_CONFIG_FILES, resolveProxyKind, type ProxyKind } from '@/lib/network/proxy-config';
import { DEFAULT_BACKEND_HOST, type ManagedNetwork } from '@/lib/network-schema';
import { findProxyNetwork, getNetworkMemberRows, type NetworkMemberRow } from './network-members';
import { AddServerDialog } from './network/add-server-dialog';
import { MemberList } from './network/member-list';
import { NetworkHeader } from './network/network-header';
import { Notice, NetworkNotices } from './network/network-notices';
import { ProxySettings } from './network/proxy-settings';
import { SetupPanel } from './network/setup-panel';
import { useNetworkPlan, usePendingNetworkServers, useRuntimeChanges } from './network/use-network-views';

/** What the confirm dialog is about. */
type Leaving = { kind: 'server'; row: NetworkMemberRow } | { kind: 'network' } | null;

const restoreText = (row: NetworkMemberRow) => {
	const original = row.member.original;
	const onlineMode = original?.onlineMode ?? true;
	const serverIp = original?.serverIp ?? '';
	return [
		`online-mode goes back to ${onlineMode}`,
		serverIp ? `server-ip to ${serverIp}` : 'it accepts connections on every address again',
		'player forwarding turns off',
		...(original?.port && original.port !== row.member.port
			? [`and its port goes back to ${original.port} if that is free`]
			: []),
	].join(', ');
};

type ViewProps = {
	network: ManagedNetwork;
	proxy: Server;
	proxyKind: ProxyKind;
	networks: ManagedNetwork[];
	servers: Server[];
};

const NetworkView: React.FC<ViewProps> = ({ network, proxy, proxyKind, networks, servers }) => {
	const { editNetwork, syncNetwork, saveStateOf, removedFrom } = useNetworkSync();
	const [adding, setAdding] = React.useState(false);
	const [leaving, setLeaving] = React.useState<Leaving>(null);

	const rows = React.useMemo(() => getNetworkMemberRows(network, servers), [network, servers]);
	const backends = rows.map((row) => row.server);
	const gone = removedFrom(network.id);
	const involved = [
		proxy,
		...backends,
		...servers.filter(
			(server) => gone.includes(server.id) && !backends.some((backend) => backend.id === server.id),
		),
	];
	const runtimeChanges = useRuntimeChanges(involved.map((server) => server.directory));
	const plan = useNetworkPlan(network, networks, servers, runtimeChanges);
	const pendingIds = usePendingNetworkServers(involved, runtimeChanges);
	const { status, error } = saveStateOf(network.id);
	const saving = status === 'saving';

	// A failed write is shown from the save state.
	const edit = (update: (current: ManagedNetwork) => ManagedNetwork) =>
		editNetwork(network.id, update).catch(() => undefined);
	const sync = () => void syncNetwork(network.id).catch(() => undefined);

	const confirmLeave = () => {
		if (!leaving) return;
		if (leaving.kind === 'server') {
			void edit((current) => removeMembers(current, [leaving.row.server.id], plan?.aliases));
			return;
		}
		void edit((current) => ({
			...removeMembers(current, current.members.map((member) => member.serverId), plan?.aliases),
			deleting: true,
		}));
	};

	const notices = (
		<NetworkNotices
			network={network}
			plan={plan}
			proxy={proxy}
			backends={backends}
			pending={involved.filter((server) => pendingIds.has(server.id))}
			saveError={error}
			saving={saving}
			onSync={sync}
		/>
	);

	const heading = (
		<div className='flex flex-wrap items-center gap-3'>
			<h2 className='truncate text-2xl font-bold'>Network</h2>
			<HelpButton topic='networks' />
			<AutoSaveIndicator status={status} onRetry={sync} />
		</div>
	);

	if (network.deleting) {
		return (
			<div className='flex flex-col gap-4'>
				{heading}
				<Notice tone='info'>
					This network is being deleted. It goes once every server has its settings back.
				</Notice>
				{notices}
				{!saving && !error && (
					<Button variant='secondary' className='self-start' onClick={sync}>
						Finish deleting
					</Button>
				)}
			</div>
		);
	}

	return (
		<div className='flex flex-col gap-4'>
			{heading}
			<NetworkHeader network={network} proxy={proxy} backends={backends} servers={servers} saving={saving} />
			{notices}

			<div className='flex flex-wrap items-end justify-between gap-3'>
				<div>
					<h3 className='text-lg font-bold'>Servers</h3>
					<p className='text-sm text-muted-foreground'>
						Joining players are sent to the first server in the try list that is online. Drag to reorder.
					</p>
				</div>
				<Button onClick={() => setAdding(true)}>
					<Plus /> Add server
				</Button>
			</div>

			{rows.length === 0 ? (
				<EmptyState
					icon={<Boxes />}
					title='No servers behind this proxy yet'
					description='Add the servers players should reach through it.'
					action={{ label: 'Add server', icon: Plus, onClick: () => setAdding(true) }}
				/>
			) : (
				<MemberList
					rows={rows}
					pendingIds={pendingIds}
					keepOneInTry={proxyKind === 'bungeecord'}
					onReorder={(ids) => void edit((current) => reorderMembers(current, ids))}
					onInTryChange={(id, inTry) => void edit((current) => setMemberInTry(current, id, inTry))}
					onRemove={(row) => setLeaving({ kind: 'server', row })}
				/>
			)}

			<div className='mt-4'>
				<ProxySettings
					network={network}
					servers={servers}
					proxyKind={proxyKind}
					pending={pendingIds.has(proxy.id)}
					onPortChange={async (basePort) => {
						await edit((current) => ({ ...current, basePort }));
					}}
					onSecretChange={async (secret) => {
						await edit((current) => ({ ...current, forwarding: { ...current.forwarding, secret } }));
					}}
					onDelete={() => setLeaving({ kind: 'network' })}
				/>
			</div>

			<AddServerDialog
				open={adding}
				onOpenChange={setAdding}
				network={network}
				networks={networks}
				servers={servers}
				proxyKind={proxyKind}
				takenNames={plan?.proxyConfig?.servers.map((entry) => entry.name) ?? []}
				onAdd={(member: NewMember) =>
					void edit((current) => addMember(current, { ...member, host: DEFAULT_BACKEND_HOST }))
				}
			/>

			<AlertDialog open={leaving !== null} onOpenChange={(open) => !open && setLeaving(null)}>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle>
							{leaving?.kind === 'server'
								? `Remove ${leaving.row.server.name} from the network?`
								: 'Delete this network?'}
						</AlertDialogTitle>
						<AlertDialogDescription>
							{leaving?.kind === 'server'
								? `It leaves ${PROXY_CONFIG_FILES[proxyKind]} and works on its own again: ${restoreText(leaving.row)}.`
								: `Every server leaves ${PROXY_CONFIG_FILES[proxyKind]} and gets its own settings back, account checks included. No server or world is deleted.`}
						</AlertDialogDescription>
					</AlertDialogHeader>
					<AlertDialogFooter>
						<AlertDialogCancel>Cancel</AlertDialogCancel>
						<AlertDialogAction variant='destructive' onClick={confirmLeave}>
							{leaving?.kind === 'network' ? 'Delete network' : 'Remove'}
						</AlertDialogAction>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>
		</div>
	);
};

type Props = {
	/** The proxy server whose network is shown. */
	server: Server;
};

/**
 * The proxy and the servers directly behind it: add, remove and order them, and
 * run them together. Every change is written to the servers' config files as it
 * is made (staged while a server runs).
 */
const ServerNetworkTab: React.FC<Props> = ({ server }) => {
	const { networks, isReady: networksReady } = useNetworks();
	const { servers, isReady: serversReady } = useServers();
	const proxyKind = resolveProxyKind(server);
	const network = React.useMemo(() => findProxyNetwork(networks, server.id), [networks, server.id]);

	// Don't flash the setup while the saved lists are still loading.
	if (!networksReady || !serversReady) {
		return (
			<div className='flex justify-center p-8'>
				<Loader2 className='size-6 animate-spin text-muted-foreground' />
			</div>
		);
	}
	if (!proxyKind) {
		return <EmptyState title='Not a proxy' description='Networks are set up on a proxy server.' />;
	}
	if (!network) {
		return <SetupPanel proxy={server} proxyKind={proxyKind} networks={networks} servers={servers} />;
	}
	return (
		<NetworkView
			key={network.id}
			network={network}
			proxy={server}
			proxyKind={proxyKind}
			networks={networks}
			servers={servers}
		/>
	);
};

export default ServerNetworkTab;
