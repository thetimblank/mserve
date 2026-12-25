/** Picks a server to put behind the proxy, and says what joining changes on it before doing it. */
import React from 'react';
import { useNavigate } from 'react-router-dom';
import { ArrowLeft, ChevronRight, Loader2, Plus, TriangleAlert } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from '@/components/ui/dialog';
import type { Server } from '@/data/servers';
import { captureOriginal, getForwardingProblem, getPaperConfigFile, getBackendSoftware } from '@/lib/network/backend-config';
import { collectTakenPorts, readBackendAddress, readBackendFiles } from '@/lib/network/plan';
import { getAddEligibility, pickBackendPort, type NewMember } from '@/lib/network/membership';
import type { ProxyKind } from '@/lib/network/proxy-config';
import { DEFAULT_BACKEND_HOST, uniqueNetworkAlias, type ManagedNetwork } from '@/lib/network-schema';
import { isJvmRunningStatus } from '@/lib/pending-settings';
import { getProviderDisplayName } from '@/lib/server-provider';
import { getErrorMessage } from '@/lib/utils';

type Draft = {
	server: Server;
	member: NewMember;
	currentPort: number | null;
	forwardingFiles: string[];
};

type Props = {
	open: boolean;
	onOpenChange: (open: boolean) => void;
	network: ManagedNetwork;
	networks: ManagedNetwork[];
	servers: Server[];
	proxyKind: ProxyKind;
	/** Names the proxy config already uses. */
	takenNames: string[];
	onAdd: (member: NewMember) => void;
};

export const AddServerDialog: React.FC<Props> = ({
	open,
	onOpenChange,
	network,
	networks,
	servers,
	proxyKind,
	takenNames,
	onAdd,
}) => {
	const navigate = useNavigate();
	const [draft, setDraft] = React.useState<Draft | null>(null);
	const [loadingId, setLoadingId] = React.useState<string | null>(null);
	const [error, setError] = React.useState<string | null>(null);
	/** The read in progress: one the dialog no longer waits for is ignored. */
	const readRef = React.useRef(0);

	React.useEffect(() => {
		if (open) return;
		readRef.current += 1;
		setDraft(null);
		setLoadingId(null);
		setError(null);
	}, [open]);

	const inNetwork = new Set(network.members.map((member) => member.serverId));
	const choices = servers
		.filter((server) => server.id !== network.proxyServerId && !inNetwork.has(server.id))
		.map((server) => ({ server, eligibility: getAddEligibility(server, networks, servers) }))
		.sort((left, right) => Number(right.eligibility.eligible) - Number(left.eligibility.eligible));

	const pick = async (server: Server) => {
		setLoadingId(server.id);
		setError(null);
		const read = (readRef.current += 1);
		try {
			const files = await readBackendFiles(server);
			if (read !== readRef.current) return;
			const address = readBackendAddress(files, server);
			const port = pickBackendPort(address.port, network.basePort, collectTakenPorts(networks, servers, server.id));
			const alias = uniqueNetworkAlias(
				server.name,
				new Set(
					[...takenNames, ...network.members.flatMap((member) => member.alias ?? [])].map((name) =>
						name.toLowerCase(),
					),
				),
			);
			const paper = getPaperConfigFile(server, files);
			setDraft({
				server,
				currentPort: address.port,
				member: { serverId: server.id, alias, port, original: captureOriginal(files, address.port) },
				forwardingFiles: [
					...(proxyKind === 'bungeecord' && getBackendSoftware(server) !== 'other' ? ['spigot.yml'] : []),
					...(proxyKind === 'velocity' && paper ? [paper] : []),
				],
			});
		} catch (caught) {
			if (read === readRef.current) setError(getErrorMessage(caught, `Could not read ${server.name}'s files.`));
		} finally {
			if (read === readRef.current) setLoadingId(null);
		}
	};

	const problem = draft ? getForwardingProblem(proxyKind, draft.server) : null;

	return (
		<Dialog open={open} onOpenChange={onOpenChange}>
			<DialogContent className='max-h-[85vh] overflow-y-auto'>
				{draft ? (
					<>
						<DialogHeader>
							<DialogTitle>Add {draft.server.name}?</DialogTitle>
							<DialogDescription>mserve changes these on {draft.server.name}:</DialogDescription>
						</DialogHeader>
						<ul className='list-disc space-y-1 pl-5 text-sm'>
							<li>
								{draft.currentPort === draft.member.port
									? `Port stays ${draft.member.port}.`
									: `Port changes${draft.currentPort === null ? '' : ` from ${draft.currentPort}`} to ${draft.member.port}.`}
							</li>
							<li>online-mode turns off, because the proxy checks players&apos; accounts instead.</li>
							<li>
								It only accepts connections from this computer (server-ip={DEFAULT_BACKEND_HOST}), so players can
								only reach it through the proxy.
							</li>
							{draft.forwardingFiles.length > 0 && (
								<li>Player forwarding is set up in {draft.forwardingFiles.join(' and ')}.</li>
							)}
							{isJvmRunningStatus(draft.server.status) && (
								<li>It is running, so the changes apply on its next start.</li>
							)}
						</ul>
						{problem && (
							<p className='flex gap-2 rounded-md border-2 border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-700 dark:text-amber-400'>
								<TriangleAlert className='mt-0.5 size-4 shrink-0' /> {problem}
							</p>
						)}
						<DialogFooter>
							<Button variant='secondary' onClick={() => setDraft(null)}>
								<ArrowLeft /> Back
							</Button>
							<Button
								onClick={() => {
									onAdd(draft.member);
									onOpenChange(false);
								}}>
								<Plus /> Add to network
							</Button>
						</DialogFooter>
					</>
				) : (
					<>
						<DialogHeader>
							<DialogTitle>Add a server</DialogTitle>
							<DialogDescription>Pick a server to put behind this proxy.</DialogDescription>
						</DialogHeader>
						{choices.length === 0 ? (
							<p className='text-sm text-muted-foreground'>There are no other servers yet.</p>
						) : (
							<ul className='flex flex-col gap-2'>
								{choices.map(({ server, eligibility }) => (
									<li key={server.id}>
										<button
											type='button'
											disabled={!eligibility.eligible || loadingId !== null}
											onClick={() => void pick(server)}
											className='flex w-full cursor-pointer items-center gap-3 rounded-lg border-2 p-3 text-left transition-colors hover:border-primary/50 hover:bg-accent/30 disabled:pointer-events-none disabled:opacity-60'>
											<span className='min-w-0 flex-1'>
												<span className='block truncate font-semibold'>{server.name}</span>
												<span className='block text-xs text-muted-foreground'>
													{eligibility.eligible
														? `${getProviderDisplayName(server.provider.name)} ${server.provider.minecraft_version ?? ''}`
														: eligibility.reason}
												</span>
											</span>
											{loadingId === server.id ? (
												<Loader2 className='size-4 shrink-0 animate-spin' />
											) : (
												<ChevronRight className='size-4 shrink-0 text-muted-foreground' />
											)}
										</button>
									</li>
								))}
							</ul>
						)}
						{error && <p className='text-sm text-destructive'>{error}</p>}
						<DialogFooter>
							<Button
								variant='secondary'
								onClick={() => navigate('/servers/new', { state: { provider: 'paper' } })}>
								<Plus /> Create a new server
							</Button>
						</DialogFooter>
					</>
				)}
			</DialogContent>
		</Dialog>
	);
};
