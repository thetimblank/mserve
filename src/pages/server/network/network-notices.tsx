/** Everything about this network that needs the user's attention, next to the list it concerns. */
import React from 'react';
import { CircleAlert, Info, RotateCcw, TriangleAlert } from 'lucide-react';

import { Button } from '@/components/ui/button';
import { canRestartStatus, type Server } from '@/data/servers';
import { getForwardingProblem } from '@/lib/network/backend-config';
import type { NetworkPlan } from '@/lib/network/plan';
import { isPlaceholderEntry, PROXY_CONFIG_FILES } from '@/lib/network/proxy-config';
import { isLoopbackHost } from '@/lib/network-diagnostics';
import type { ManagedNetwork } from '@/lib/network-schema';
import { cn } from '@/lib/utils';

export type NoticeTone = 'error' | 'warning' | 'info';

const TONES: Record<NoticeTone, { icon: React.ElementType; className: string }> = {
	error: { icon: CircleAlert, className: 'border-destructive/40 bg-destructive/10 text-destructive' },
	warning: {
		icon: TriangleAlert,
		className: 'border-amber-500/40 bg-amber-500/10 text-amber-700 dark:text-amber-400',
	},
	info: { icon: Info, className: 'border-border bg-muted/40 text-foreground' },
};

export const Notice: React.FC<{ tone: NoticeTone; children: React.ReactNode; action?: React.ReactNode }> = ({
	tone,
	children,
	action,
}) => {
	const { icon: Icon, className } = TONES[tone];
	return (
		<div
			role={tone === 'error' ? 'alert' : undefined}
			className={cn('flex flex-wrap items-center gap-3 rounded-lg border-2 p-3 text-sm', className)}>
			<Icon className='size-4 shrink-0' />
			<div className='min-w-0 flex-1 basis-60'>{children}</div>
			{action}
		</div>
	);
};

/** "A", "A and B", "A, B and C". */
export const listNames = (names: string[]) =>
	names.length < 2 ? (names[0] ?? '') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;

type Props = {
	network: ManagedNetwork;
	plan: NetworkPlan | null;
	proxy: Server;
	/** The backends, in card order. */
	backends: Server[];
	/** Servers with changes that wait for their next start. */
	pending: Server[];
	/** The last write failed: why. */
	saveError: string | null;
	saving: boolean;
	onSync: () => void;
};

export const NetworkNotices: React.FC<Props> = ({
	network,
	plan,
	proxy,
	backends,
	pending,
	saveError,
	saving,
	onSync,
}) => {
	const kind = plan?.proxyKind ?? null;
	const file = kind ? PROXY_CONFIG_FILES[kind] : null;
	const config = plan?.proxyConfig ?? null;
	const running = pending.filter((server) => canRestartStatus(server.status));
	const idle = pending.filter((server) => !canRestartStatus(server.status));
	const exposed = network.members.filter((member) => !isLoopbackHost(member.host));
	const nameOf = (serverId: string) => backends.find((server) => server.id === serverId)?.name ?? serverId;

	const members = new Set(plan?.aliases.values());
	const unmanaged =
		config && kind
			? config.servers
					.filter((entry) => !members.has(entry.name) && !isPlaceholderEntry(kind, entry))
					.map((entry) => entry.name)
			: [];

	const retry = (label: string) => (
		<Button variant='secondary' onClick={onSync} disabled={saving}>
			<RotateCcw /> {label}
		</Button>
	);
	const stale = [
		...new Set((plan?.changes ?? []).map((change) => `${change.label} on ${change.serverName}`)),
	];

	return (
		<div className='flex flex-col gap-2 empty:hidden'>
			{saveError ? (
				<Notice tone='error' action={retry('Retry')}>
					<p className='font-semibold'>Not everything was saved.</p>
					<p className='break-words'>{saveError}</p>
				</Notice>
			) : (
				<>
					{plan?.problems.map((problem) => (
						<Notice key={`${problem.serverId} ${problem.message}`} tone='error' action={retry('Retry')}>
							<span className='font-semibold'>{problem.serverName}:</span> {problem.message}
						</Notice>
					))}
					{!saving && stale.length > 0 && (
						<Notice tone='warning' action={retry('Update files')}>
							<p className='font-semibold'>Some server files don&apos;t match this list.</p>
							<p>Updating changes {listNames(stale)}.</p>
						</Notice>
					)}
				</>
			)}

			{running.length > 0 && (
				<Notice tone='warning'>
					Restart {listNames(running.map((server) => server.name))} to apply the changes.
				</Notice>
			)}
			{idle.length > 0 && (
				<Notice tone='info'>
					Changes for {listNames(idle.map((server) => server.name))} apply on the next start.
				</Notice>
			)}

			{config && !config.onlineMode && (
				<Notice tone='warning'>
					{proxy.name} has online-mode off, so anyone can join under any name. Turn it on in {file} unless you
					mean to run without account checks.
				</Notice>
			)}
			{exposed.length > 0 && (
				<Notice tone={kind === 'bungeecord' ? 'error' : 'warning'}>
					{listNames(exposed.map((member) => `${nameOf(member.serverId)} (${member.host})`))}{' '}
					{exposed.length === 1 ? 'is' : 'are'} reachable from outside this computer. Players who connect there
					skip the proxy
					{kind === 'bungeecord' ? ' and can pretend to be anyone, including an operator.' : '.'}
				</Notice>
			)}
			{kind === 'bungeecord' && backends.length > 0 && (
				<Notice tone='info'>
					BungeeCord forwarding has no secret: a backend trusts whoever connects to it. Keep backends on this
					computer only and never forward their ports.
				</Notice>
			)}
			{kind &&
				backends.map((server) => {
					const problem = getForwardingProblem(kind, server);
					return problem ? (
						<Notice key={server.id} tone='warning'>
							<span className='font-semibold'>{server.name}:</span> {problem}
						</Notice>
					) : null;
				})}
			{network.members.length > 0 && !network.members.some((member) => member.inTry) && (
				<Notice tone='warning'>
					No server is in the try list, so joining players have nowhere to go.
				</Notice>
			)}
			{unmanaged.length > 0 && (
				<Notice tone='info'>
					{file} also lists {listNames(unmanaged)}. mserve leaves{' '}
					{unmanaged.length === 1 ? 'that entry' : 'those entries'} alone.
				</Notice>
			)}
		</div>
	);
};
