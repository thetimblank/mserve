import React from 'react';
import { Link } from 'react-router-dom';
import { toast } from 'sonner';
import {
	AlertCircle,
	AlertTriangle,
	ArrowDown,
	ArrowUp,
	Circle,
	CircleCheck,
	Copy,
	HelpCircle,
	Plus,
	RefreshCw,
	ShieldCheck,
	Trash2,
} from 'lucide-react';
import clsx from 'clsx';

import { HelpButton } from '@/components/help/help-button';

import type { Server } from '@/data/servers';
import type { NetworkUpdate } from '@/data/networks';
import { useExperience } from '@/data/user';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Checkbox } from '@/components/ui/checkbox';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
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
import { resolveProviderKind } from '@/lib/server-provider-capabilities';
import { getProviderDisplayName } from '@/lib/server-provider';
import {
	DEFAULT_BACKEND_HOST,
	generateForwardingSecret,
	type ManagedNetwork,
	type NetworkMember,
} from '@/lib/network-schema';
import { isVelocityProxy, type NetworkDiagnostic } from '@/lib/network-config-engine';

interface NetworkInspectorProps {
	network: ManagedNetwork;
	servers: Server[];
	diagnostics: NetworkDiagnostic[];
	onUpdate: (update: NetworkUpdate) => void;
	onDelete: () => void;
}

const SectionLabel: React.FC<{ children: React.ReactNode }> = ({ children }) => (
	<p className='mb-2 flex items-center gap-1.5 text-xs font-bold uppercase tracking-wider text-muted-foreground'>
		{children}
	</p>
);

const ChecklistRow: React.FC<{ done: boolean; children: React.ReactNode }> = ({ done, children }) => (
	<li className='flex items-center gap-2 text-xs'>
		{done ? (
			<CircleCheck className='size-4 shrink-0 text-emerald-500' />
		) : (
			<Circle className='size-4 shrink-0 text-muted-foreground/50' />
		)}
		<span className={done ? 'text-muted-foreground line-through' : ''}>{children}</span>
	</li>
);

const MemberRow: React.FC<{
	member: NetworkMember;
	server: Server | undefined;
	index: number;
	total: number;
	advancedMode: boolean;
	onChange: (next: Partial<NetworkMember>) => void;
	onMove: (direction: -1 | 1) => void;
	onRemove: () => void;
}> = ({ member, server, index, total, advancedMode, onChange, onMove, onRemove }) => {
	const [host, setHost] = React.useState(member.host);

	React.useEffect(() => setHost(member.host), [member.host]);

	return (
		<div className='rounded-xl border-2 bg-card p-3'>
			<div className='flex items-center justify-between gap-2'>
				<p className='min-w-0 flex-1 truncate text-sm font-semibold'>
					{server?.name ?? 'Missing server'}
				</p>
				<span className='shrink-0 font-mono text-xs text-muted-foreground'>:{member.port}</span>
			</div>

			{advancedMode && (
				<label className='mt-2 flex flex-col gap-1'>
					<span className='inline-flex items-center gap-1 text-[11px] text-muted-foreground'>
						Host
						<Tooltip>
							<TooltipTrigger asChild>
								<HelpCircle className='size-3 cursor-help' />
							</TooltipTrigger>
							<TooltipContent className='max-w-64'>
								<p>
									The address the proxy uses to reach this backend. Keep{' '}
									<span className='font-mono'>127.0.0.1</span> when it runs on this machine; set a LAN
									IP or hostname to route a backend on another machine.
								</p>
							</TooltipContent>
						</Tooltip>
					</span>
					<Input
						value={host}
						onChange={(event) => setHost(event.target.value)}
						onBlur={() => {
							const trimmed = host.trim() || DEFAULT_BACKEND_HOST;
							setHost(trimmed);
							if (trimmed !== member.host) onChange({ host: trimmed });
						}}
						className='h-8'
					/>
				</label>
			)}

			<div className='mt-2 flex items-center justify-between'>
				<label className='flex cursor-pointer items-center gap-2 text-xs text-muted-foreground'>
					<Checkbox
						checked={member.inTry}
						onCheckedChange={(checked) => onChange({ inTry: checked === true })}
					/>
					In fallback (try)
				</label>
				<div className='flex items-center gap-1'>
					<Button
						variant='ghost'
						size='icon-xs'
						disabled={index === 0}
						onClick={() => onMove(-1)}
						title='Move up'>
						<ArrowUp />
					</Button>
					<Button
						variant='ghost'
						size='icon-xs'
						disabled={index === total - 1}
						onClick={() => onMove(1)}
						title='Move down'>
						<ArrowDown />
					</Button>
					<Button
						variant='ghost'
						size='icon-xs'
						className='text-destructive'
						onClick={onRemove}
						title='Remove from network'>
						<Trash2 />
					</Button>
				</div>
			</div>
		</div>
	);
};

export const NetworkInspector: React.FC<NetworkInspectorProps> = ({
	network,
	servers,
	diagnostics,
	onUpdate,
	onDelete,
}) => {
	const byId = React.useMemo(() => new Map(servers.map((server) => [server.id, server])), [servers]);
	const { isAdvanced } = useExperience();
	const [name, setName] = React.useState(network.name);
	React.useEffect(() => setName(network.name), [network.name]);

	const [basePort, setBasePort] = React.useState(String(network.basePort));
	React.useEffect(() => setBasePort(String(network.basePort)), [network.basePort]);

	const [pendingRemoval, setPendingRemoval] = React.useState<{ serverId: string; name: string } | null>(null);
	const [confirmDeleteOpen, setConfirmDeleteOpen] = React.useState(false);

	// Only Velocity can route a network (see isVelocityProxy).
	const proxies = React.useMemo(() => servers.filter(isVelocityProxy), [servers]);

	const memberIds = React.useMemo(
		() => new Set(network.members.map((member) => member.serverId)),
		[network.members],
	);

	// Any server that isn't the chosen proxy and isn't already a member can be a
	// backend. We deliberately do NOT filter on provider kind — imported or
	// unrecognized providers must still be selectable. Non-Paper backends just
	// get a "no auto-forwarding" warning later.
	const candidateBackends = React.useMemo(
		() => servers.filter((server) => server.id !== network.proxyServerId && !memberIds.has(server.id)),
		[servers, network.proxyServerId, memberIds],
	);

	const orderedMembers = React.useMemo(
		() => [...network.members].sort((left, right) => left.tryIndex - right.tryIndex),
		[network.members],
	);

	const setMembers = (members: NetworkMember[]) => onUpdate({ members });

	const updateMember = (serverId: string, next: Partial<NetworkMember>) =>
		setMembers(network.members.map((member) => (member.serverId === serverId ? { ...member, ...next } : member)));

	const moveMember = (serverId: string, direction: -1 | 1) => {
		const ordered = [...orderedMembers];
		const index = ordered.findIndex((member) => member.serverId === serverId);
		const target = index + direction;
		if (index < 0 || target < 0 || target >= ordered.length) return;
		[ordered[index], ordered[target]] = [ordered[target], ordered[index]];
		setMembers(ordered.map((member, position) => ({ ...member, tryIndex: position })));
	};

	const addBackend = (server: Server) => {
		const member: NetworkMember = {
			serverId: server.id,
			host: DEFAULT_BACKEND_HOST,
			port: 0,
			inTry: true,
			tryIndex: network.members.length,
		};
		setMembers([...network.members, member]);
	};

	const commitBasePort = () => {
		const parsed = Number(basePort);
		if (Number.isInteger(parsed) && parsed >= 1 && parsed <= 65535) {
			if (parsed !== network.basePort) onUpdate({ basePort: parsed });
			else setBasePort(String(network.basePort));
		} else {
			setBasePort(String(network.basePort));
		}
	};

	const confirmRemoval = () => {
		if (!pendingRemoval) return;
		setMembers(network.members.filter((entry) => entry.serverId !== pendingRemoval.serverId));
		setPendingRemoval(null);
	};

	const regenerateSecret = () => {
		onUpdate({ forwarding: { mode: 'modern', secret: generateForwardingSecret() } });
		toast.success('Generated a new forwarding secret.');
	};

	const copySecret = async () => {
		try {
			await navigator.clipboard.writeText(network.forwarding.secret);
			toast.success('Forwarding secret copied.');
		} catch {
			toast.error('Could not copy to clipboard.');
		}
	};

	const isSetupComplete = Boolean(network.proxyServerId) && network.members.length > 0;

	return (
		<div className='flex h-full flex-col gap-5 overflow-y-auto p-1'>
			{!isSetupComplete && (
				<div className='rounded-xl border-2 border-dashed bg-muted/20 p-3'>
					<p className='mb-2 text-xs font-bold uppercase tracking-wider text-muted-foreground'>
						Finish setting up
					</p>
					<ul className='space-y-1.5'>
						<ChecklistRow done={Boolean(network.proxyServerId)}>Choose a proxy server</ChecklistRow>
						<ChecklistRow done={network.members.length > 0}>Add at least one backend</ChecklistRow>
						<ChecklistRow done={false}>Apply changes to write the config files</ChecklistRow>
					</ul>
				</div>
			)}

			<div>
				<SectionLabel>Network name</SectionLabel>
				<Input
					value={name}
					onChange={(event) => setName(event.target.value)}
					onBlur={() => {
						const trimmed = name.trim();
						if (trimmed && trimmed !== network.name) onUpdate({ name: trimmed });
						else setName(network.name);
					}}
				/>
			</div>

			<div>
				<SectionLabel>Proxy</SectionLabel>
				{proxies.length === 0 ? (
					<div className='rounded-lg border-2 border-dashed p-3 text-xs text-muted-foreground'>
						<p>No Velocity proxy servers yet. A proxy is the front door players connect to.</p>
						<Button asChild size='sm' variant='secondary' className='mt-2 w-full'>
							<Link to='/servers/new'>Create a Velocity proxy</Link>
						</Button>
					</div>
				) : (
					<Select
						value={network.proxyServerId ?? undefined}
						onValueChange={(value) => onUpdate({ proxyServerId: value })}>
						<SelectTrigger className='w-full'>
							<SelectValue placeholder='Choose a proxy server' />
						</SelectTrigger>
						<SelectContent>
							{proxies.map((proxy) => (
								<SelectItem key={proxy.id} value={proxy.id}>
									{proxy.name} · {getProviderDisplayName(proxy.provider.name)}
								</SelectItem>
							))}
						</SelectContent>
					</Select>
				)}
			</div>

			<div>
				<SectionLabel>
					Base port <HelpButton topic='port-forwarding' className='size-5' />
				</SectionLabel>
				<Input
					type='number'
					min={1}
					max={65535}
					value={basePort}
					onChange={(event) => setBasePort(event.target.value)}
					onBlur={commitBasePort}
					onKeyDown={(event) => {
						if (event.key === 'Enter') event.currentTarget.blur();
					}}
				/>
				<p className='mt-1 text-[11px] text-muted-foreground'>
					Players connect to the proxy here. Backend ports auto-assign from {network.basePort + 1}.
				</p>
			</div>

			<div>
				<div className='mb-2'>
					<SectionLabel>Backends ({network.members.length})</SectionLabel>
				</div>

				<div className='flex flex-col gap-2'>
					{orderedMembers.map((member, index) => (
						<MemberRow
							key={member.serverId}
							member={member}
							server={byId.get(member.serverId)}
							index={index}
							total={orderedMembers.length}
							advancedMode={isAdvanced}
							onChange={(next) => updateMember(member.serverId, next)}
							onMove={(direction) => moveMember(member.serverId, direction)}
							onRemove={() =>
								setPendingRemoval({
									serverId: member.serverId,
									name: byId.get(member.serverId)?.name ?? 'this server',
								})
							}
						/>
					))}
					{network.members.length === 0 && (
						<p className='rounded-lg border-2 border-dashed p-3 text-xs text-muted-foreground'>
							No backends yet. Add a server below (Paper/Folia get automatic forwarding).
						</p>
					)}
				</div>

				<div className='mt-2'>
					{candidateBackends.length > 0 ? (
						<div className='flex flex-col gap-1.5'>
							<p className='text-[11px] text-muted-foreground'>Add a backend</p>
							<div className='flex flex-wrap gap-1.5'>
								{candidateBackends.map((server) => {
									const kind = resolveProviderKind(server.provider);
									return (
										<button
											key={server.id}
											type='button'
											onClick={() => addBackend(server)}
											className='inline-flex items-center gap-1.5 rounded-lg border-2 px-2.5 py-1.5 text-xs font-medium transition-colors hover:bg-muted'
											title={`Add ${server.name} as a backend`}>
											<Plus className='size-3.5' />
											{server.name}
											<span className='text-muted-foreground'>
												· {getProviderDisplayName(server.provider.name)}
											</span>
											{kind === 'proxy' && (
												<span className='rounded bg-amber-500/15 px-1 text-[10px] text-amber-600 dark:text-amber-400'>
													proxy
												</span>
											)}
										</button>
									);
								})}
							</div>
						</div>
					) : (
						<p className='rounded-lg border-2 border-dashed p-3 text-center text-xs text-muted-foreground'>
							{servers.length <= (network.proxyServerId ? 1 : 0) + network.members.length
								? 'No other servers available to add. Create a server from the Create Server flow.'
								: 'All eligible servers are already in this network.'}
						</p>
					)}
				</div>
			</div>

			{isAdvanced && (
				<div>
					<SectionLabel>Modern forwarding secret</SectionLabel>
					<div className='flex items-center gap-2'>
						<Input readOnly value={network.forwarding.secret} className='font-mono text-xs' />
						<Button variant='secondary' size='icon' onClick={copySecret} title='Copy secret'>
							<Copy />
						</Button>
						<Button variant='secondary' size='icon' onClick={regenerateSecret} title='Regenerate secret'>
							<RefreshCw />
						</Button>
					</div>
					<p className='mt-1 flex items-center gap-1 text-[11px] text-muted-foreground'>
						<ShieldCheck className='size-3' /> Synced to the proxy and every Paper/Folia backend on apply.
					</p>
				</div>
			)}

			{diagnostics.length > 0 && (
				<div>
					<SectionLabel>Diagnostics</SectionLabel>
					<div className='flex flex-col gap-1.5'>
						{diagnostics.map((diagnostic, index) => (
							<div
								key={index}
								className={clsx(
									'flex items-start gap-2 rounded-lg border-2 p-2 text-xs',
									diagnostic.level === 'error'
										? 'border-destructive/40 bg-destructive/10 text-destructive'
										: 'border-amber-500/40 bg-amber-500/10 text-amber-600 dark:text-amber-400',
								)}>
								{diagnostic.level === 'error' ? (
									<AlertCircle className='mt-0.5 size-3.5 shrink-0' />
								) : (
									<AlertTriangle className='mt-0.5 size-3.5 shrink-0' />
								)}
								<span>{diagnostic.message}</span>
							</div>
						))}
					</div>
				</div>
			)}

			<div className='mt-auto pt-2'>
				<Button variant='destructive-secondary' className='w-full' onClick={() => setConfirmDeleteOpen(true)}>
					<Trash2 /> Delete network
				</Button>
			</div>

			<AlertDialog open={confirmDeleteOpen} onOpenChange={setConfirmDeleteOpen}>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle>Delete "{network.name}"?</AlertDialogTitle>
						<AlertDialogDescription>
							This removes the network definition only. Your servers and any config files already
							applied to them are untouched.
						</AlertDialogDescription>
					</AlertDialogHeader>
					<AlertDialogFooter>
						<AlertDialogCancel>Cancel</AlertDialogCancel>
						<AlertDialogAction
							variant='destructive'
							onClick={() => {
								setConfirmDeleteOpen(false);
								onDelete();
							}}>
							Delete network
						</AlertDialogAction>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>

			<AlertDialog open={pendingRemoval !== null} onOpenChange={(open) => !open && setPendingRemoval(null)}>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle>Remove {pendingRemoval?.name} from this network?</AlertDialogTitle>
						<AlertDialogDescription>
							This removes the backend from the network and frees its auto-assigned port. The server itself
							is not deleted.
						</AlertDialogDescription>
					</AlertDialogHeader>
					<AlertDialogFooter>
						<AlertDialogCancel>Cancel</AlertDialogCancel>
						<AlertDialogAction variant='destructive' onClick={confirmRemoval}>
							Remove
						</AlertDialogAction>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>
		</div>
	);
};
