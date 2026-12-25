import React from 'react';
import {
	Activity,
	Archive,
	ArrowDownToLine,
	ArrowUpCircle,
	Boxes,
	ChevronDown,
	CircleCheck,
	Clipboard,
	ClipboardCheck,
	Clock,
	Coffee,
	Cpu,
	Eye,
	EyeOff,
	Globe,
	MemoryStick,
	Moon,
	OctagonX,
	Package,
	RefreshCcw,
	TriangleAlert,
	Users,
	Wifi,
} from 'lucide-react';
import { AnimatePresence, m } from 'motion/react';
import { Link } from 'react-router-dom';
import { Button } from '@/components/ui/button';
import { HelpButton } from '@/components/help/help-button';
import OpenFolderButton from '@/components/open-folder-button';
import ServerStatus from '@/components/server-status';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { Card, CardContent } from '@/components/ui/card';
import {
	canForceKillStatus,
	canRestartStatus,
	canSleepServer,
	canStartStatus,
	canStopStatus,
	forceKillActionLabel,
	type Server,
	startActionLabel,
	stopActionLabel,
} from '@/data/servers';
import { useExperience, useServerPageDisplay } from '@/data/user';
import { useServerUpdates } from '@/data/server-updates';
import { type JavaRuntimeInfo } from '@/lib/java-runtime-service';
import { javaResolutionLabel, resolveServerJavaExecutable } from '@/lib/java-resolution';
import { isProxyProvider } from '@/lib/server-provider';
import { getServerProviderCapabilities } from '@/lib/server-provider-capabilities';
import { formatBytes, getPrimaryMinecraftVersion } from '@/lib/utils';
import { formatDetailedUptime } from './server-utils';
import { useServerTunnel } from './hooks/use-server-tunnel';
import { TunnelSetupPrompt } from './tunnel-setup-prompt';
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard';
import { missingPublicIpText, usePublicIp } from '@/hooks/use-ip-address';
import { usePersistedBoolean } from '@/hooks/use-persisted-boolean';
import MetricCard from './stats/metric-card';
import { useServerTelemetryHistory } from './stats/use-server-telemetry-history';
import {
	METRIC_COLORS,
	formatPercent,
	formatRamUsage,
	latestReading,
	ramPercentDomain,
	toChartData,
} from './stats/stats-utils';
import { formatRamSetting, resolveHeapGb } from '@/lib/ram-utils';
import { cn } from '@/lib/utils';

type Props = {
	server: Server;
	javaInstallationDefault: string;
	javaRuntimes: JavaRuntimeInfo[];
	isBusy: boolean;
	onStart: () => void;
	onStop: () => void;
	onSleep: () => void;
	onRestart: () => void;
	onForceKill: () => void;
};

export const DETAILS_COLLAPSED_STORAGE_KEY = 'mserve.overview-details-collapsed.v1';

const UPTIME_REFRESH_MS = 1000;
// Short rolling window feeding the overview sparklines.
const SPARK_WINDOW_MS = 30 * 60 * 1000;

const UptimeText: React.FC<{ uptime: Date }> = React.memo(({ uptime }) => {
	const [, setTick] = React.useState(0);

	React.useEffect(() => {
		const intervalId = window.setInterval(() => {
			setTick((value) => value + 1);
		}, UPTIME_REFRESH_MS);

		return () => window.clearInterval(intervalId);
	}, [uptime]);

	return <>{formatDetailedUptime(uptime)}</>;
});

UptimeText.displayName = 'UptimeText';

const DetailItem: React.FC<{ icon: React.ReactNode; label: string; children: React.ReactNode }> = ({
	icon,
	label,
	children,
}) => (
	<div className='flex items-center gap-2 text-sm'>
		<span className='text-muted-foreground [&_svg]:size-4'>{icon}</span>
		<span className='text-muted-foreground'>{label}</span>
		<span className='ml-auto truncate font-medium'>{children}</span>
	</div>
);

const ServerOverviewPanel: React.FC<Props> = ({
	server,
	javaInstallationDefault,
	javaRuntimes,
	isBusy,
	onStart,
	onStop,
	onSleep,
	onRestart,
	onForceKill,
}) => {
	const isOffline = server.status === 'offline';
	const isSleeping = server.status === 'sleeping';
	const isProxy = isProxyProvider(server.provider);
	const capabilities = getServerProviderCapabilities(server.provider);
	const showRamBytes = useExperience().atLeast('standard');
	const { showLiveStats, showDetails } = useServerPageDisplay();
	const [detailsCollapsed, setDetailsCollapsed] = usePersistedBoolean(DETAILS_COLLAPSED_STORAGE_KEY, false);
	const { getEntry: getUpdateEntry } = useServerUpdates();
	const updateEntry = getUpdateEntry(server.id);
	const availableUpdate =
		updateEntry.status === 'result' && updateEntry.check.status === 'update-available'
			? updateEntry.check
			: null;

	const tunnel = useServerTunnel(server.directory);
	const tunnelAddress = tunnel.address;
	const showTunnel =
		server.status === 'online' && tunnel.enabled && tunnel.status === 'online' && tunnelAddress != null;

	const publicIp = usePublicIp();
	const [ipHidden, setIpHidden] = React.useState(true);
	const { copied, copy: copyToClipboard } = useCopyToClipboard();
	const { copied: tunnelCopied, copy: copyTunnel } = useCopyToClipboard();
	// The live runtime keeps `telemetry_port` in sync with the port the server is
	// actually bound to; a server that has never reported one uses the MC default.
	const connectPort = server.telemetry_port ?? 25565;
	// Minecraft's default port (25565) is implied by clients, so showing/copying it
	// is redundant — omit the suffix only for that one port.
	const showConnectPort = connectPort !== 25565;
	const connectAddress = !publicIp ? null : showConnectPort ? `${publicIp}:${connectPort}` : publicIp;

	const createdDateText = React.useMemo(() => {
		if (!server.created_at) return null;
		const value = new Date(server.created_at);
		if (Number.isNaN(value.getTime())) return null;
		return value.toLocaleDateString();
	}, [server.created_at]);

	const storageLimitBytes = React.useMemo(
		() => Math.max(1, Number(server.storage_limit) || 1) * 1024 * 1024 * 1024,
		[server.storage_limit],
	);
	const displayVersion = server.stats.server_version ?? server.provider.minecraft_version ?? null;
	const displayProviderVersion = server.stats.provider_version ?? server.provider.provider_version;
	const effectiveJavaRuntimeLabel = javaResolutionLabel(
		resolveServerJavaExecutable({
			provider: server.provider,
			javaInstallation: server.java_installation,
			globalDefault: javaInstallationDefault,
			runtimes: javaRuntimes,
		}),
	);
	const shouldShowWorldAndBackupSizes = !isProxy;
	const isBackupsNearStorageLimit = server.stats.backups_size_bytes >= Math.floor(storageLimitBytes * 0.9);

	// Recent history drives the metric sparklines; only while the server is up.
	const { points } = useServerTelemetryHistory(server.id, SPARK_WINDOW_MS, {
		maxPoints: 40,
		refreshMs: 10000,
		enabled: !isOffline && showLiveStats,
	});
	const sparkData = React.useMemo(() => toChartData(points), [points]);

	// RAM can read past 100% (Java's off-heap memory), so the sparkline can't be pinned to [0, 100].
	const ramSparkDomain = React.useMemo(() => ramPercentDomain(sparkData), [sparkData]);

	const latestRamBytes = React.useMemo(() => latestReading(sparkData, 'ramBytes'), [sparkData]);

	return (
		<Card className='rounded-b-none'>
			<CardContent className='flex flex-col gap-6'>
				<TunnelSetupPrompt tunnel={tunnel} />
				<div className='flex items-center gap-x-8 gap-y-4'>
					<ServerStatus server={server} size='xl' className='self-start' />
					<div className='flex flex-col gap-2 flex-1 w-full'>
						<div className='flex flex-wrap gap-2 w-full'>
							{canStopStatus(server.status) && (
								<Button onClick={onStop} disabled={isBusy}>
									<OctagonX />
									<p>{stopActionLabel(server.status)}</p>
								</Button>
							)}
							{canRestartStatus(server.status) && (
								<Button variant='secondary' onClick={onRestart} disabled={isBusy}>
									<RefreshCcw />
									<p>Restart</p>
								</Button>
							)}
							{canSleepServer(server) && (
								<Button variant='secondary' onClick={onSleep} disabled={isBusy}>
									<Moon />
									<p>Sleep</p>
								</Button>
							)}
							{canStartStatus(server.status) && (
								<Button onClick={onStart} disabled={isBusy}>
									{isSleeping ? <Moon /> : <CircleCheck />}
									<p>{startActionLabel(server.status)}</p>
								</Button>
							)}
							{canForceKillStatus(server.status) && (
								<Button variant='destructive-secondary' onClick={onForceKill} disabled={isBusy}>
									<OctagonX />
									<p>{forceKillActionLabel(server.status)}</p>
								</Button>
							)}
							<OpenFolderButton directory={server.directory} disabled={isBusy} />
							{server.status === 'online' && (
								<div className='flex items-center gap-2 rounded-md bg-card dark:bg-secondary/50 border-2 dark:border-none px-3 py-1 text-sm'>
									<Wifi className='size-4 shrink-0 text-sky-500' />
									<p className='text-muted-foreground select-none'>Connect:</p>
									<HelpButton topic='connecting' />
									<p>
										<span className='font-mono text-sky-500'>
											{publicIp === null ? (
												<span className='blur-sm select-none text-muted-foreground'>
													Loading…
												</span>
											) : publicIp === false ? (
												<span className='select-none text-muted-foreground'>{missingPublicIpText()}</span>
											) : ipHidden ? (
												<span className='blur-sm select-none'>XXX.XXX.X.X</span>
											) : (
												publicIp
											)}
										</span>
										{showConnectPort && publicIp !== false && (
											<span className='font-mono text-sky-500'>:{connectPort}</span>
										)}
									</p>
									<div className='flex'>
										<Tooltip>
											<TooltipTrigger asChild>
												<Button
													variant='ghost'
													size='sm'
													className='h-6 w-6 p-0 text-muted-foreground hover:text-foreground'
													onClick={() => setIpHidden((h) => !h)}>
													{ipHidden ? (
														<Eye className='size-3.5' />
													) : (
														<EyeOff className='size-3.5' />
													)}
												</Button>
											</TooltipTrigger>
											<TooltipContent>{ipHidden ? 'Show IP' : 'Hide IP'}</TooltipContent>
										</Tooltip>
										<Tooltip>
											<TooltipTrigger asChild>
												<Button
													variant='ghost'
													size='sm'
													className='h-6 w-6 p-0 text-muted-foreground hover:text-foreground'
													disabled={!connectAddress}
													onClick={() => copyToClipboard(connectAddress)}>
													{copied ? (
														<ClipboardCheck className='size-3.5' />
													) : (
														<Clipboard className='size-3.5' />
													)}
												</Button>
											</TooltipTrigger>
											<TooltipContent>{copied ? 'Copied IP' : 'Copy IP'}</TooltipContent>
										</Tooltip>
									</div>
								</div>
							)}
							{showTunnel && (
								<div className='flex items-center gap-2 rounded-md bg-card dark:bg-secondary/50 border-2 dark:border-none px-3 py-1 text-sm'>
									<Globe className='size-4 shrink-0 text-emerald-500' />
									<p className='text-muted-foreground select-none'>Tunnel:</p>
									<span className='font-mono text-emerald-500'>{tunnelAddress}</span>
									<Tooltip>
										<TooltipTrigger asChild>
											<Button
												variant='ghost'
												size='sm'
												className='h-6 w-6 p-0 text-muted-foreground hover:text-foreground'
												onClick={() => copyTunnel(tunnelAddress)}>
												{tunnelCopied ? (
													<ClipboardCheck className='size-3.5' />
												) : (
													<Clipboard className='size-3.5' />
												)}
											</Button>
										</TooltipTrigger>
										<TooltipContent>
											{tunnelCopied ? 'Copied address' : 'Copy tunnel address'}
										</TooltipContent>
									</Tooltip>
								</div>
							)}
						</div>
						{showLiveStats && (
							<div className='grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5'>
								<MetricCard
									icon={<Cpu />}
									label='CPU'
									color={METRIC_COLORS.cpu}
									value={
										isOffline || server.stats.cpu_used == null
											? null
											: formatPercent(server.stats.cpu_used)
									}
									sparkData={sparkData}
									sparkKey='cpuUsed'
									sparkDomain={[0, 100]}
								/>
								<MetricCard
									icon={<MemoryStick />}
									label='RAM'
									color={METRIC_COLORS.ram}
									value={
										isOffline || server.stats.ram_used == null ? null : showRamBytes &&
										  latestRamBytes != null ? (
											<>
												{formatPercent(server.stats.ram_used)}
												<div className='text-xs font-normal text-muted-foreground mt-0.5 leading-none'>
													{formatRamUsage(latestRamBytes, resolveHeapGb(server))}
												</div>
											</>
										) : (
											formatPercent(server.stats.ram_used)
										)
									}
									sparkData={sparkData}
									sparkKey='ramUsed'
									sparkDomain={ramSparkDomain}
								/>
								<MetricCard
									icon={<Users />}
									label='Players'
									color={METRIC_COLORS.players}
									value={
										server.status === 'online'
											? `${server.stats.players_online ?? 0}/${server.stats.players_max ?? 0}`
											: null
									}
									sparkData={sparkData}
									sparkKey='playersOnline'
									sparkDomain={[0, 'auto']}
								/>
								{capabilities.supportsTpsCommand && (
									<MetricCard
										icon={<Activity />}
										label='TPS'
										color={METRIC_COLORS.tps}
										value={isOffline || server.stats.tps == null ? null : server.stats.tps.toFixed(2)}
										sparkData={sparkData}
										sparkKey='tps'
										sparkDomain={[0, 20]}
									/>
								)}
								<MetricCard
									icon={<Clock />}
									label='Uptime'
									color={METRIC_COLORS.online}
									value={
										server.status === 'online' && server.stats.uptime ? (
											<UptimeText uptime={server.stats.uptime} />
										) : null
									}
								/>
							</div>
						)}
					</div>
				</div>

				{showDetails && (
					<div>
						<h3 className='text-xs font-semibold uppercase tracking-wide text-muted-foreground'>
							<button
								type='button'
								aria-expanded={!detailsCollapsed}
								onClick={() => setDetailsCollapsed((collapsed) => !collapsed)}
								className='flex w-full cursor-pointer items-center justify-between rounded-sm uppercase hover:text-foreground'>
								Details
								<ChevronDown
									className={cn('size-4 transition-transform', detailsCollapsed && '-rotate-90')}
								/>
							</button>
						</h3>
						<AnimatePresence initial={false}>
							{!detailsCollapsed && (
								<m.div
									id='server-overview-details'
									initial={{ height: 0, opacity: 0 }}
									animate={{ height: 'auto', opacity: 1 }}
									exit={{ height: 0, opacity: 0 }}
									transition={{ type: 'spring', duration: 0.25, bounce: 0 }}
									className='overflow-hidden'>
									<div className='grid gap-x-8 gap-y-2.5 pt-3 sm:grid-cols-2'>
										{displayVersion &&
											(() => {
												const primary = getPrimaryMinecraftVersion(displayVersion);
												return (
													<DetailItem icon={<ArrowDownToLine />} label='Version'>
														{primary ? (
															<Tooltip>
																<TooltipTrigger asChild>
																	<span>{primary}</span>
																</TooltipTrigger>
																<TooltipContent className='max-w-40 text-wrap text-white dark:text-black'>
																	{displayVersion}
																</TooltipContent>
															</Tooltip>
														) : (
															displayVersion
														)}
													</DetailItem>
												);
											})()}
										<DetailItem icon={<Package />} label='Provider'>
											{server.provider.name}
										</DetailItem>
										{displayProviderVersion && (
											<DetailItem icon={<Boxes />} label='Detected runtime'>
												{displayProviderVersion}
											</DetailItem>
										)}
										<DetailItem icon={<Boxes />} label='Jar file'>
											{server.file}
										</DetailItem>
										{availableUpdate && (
											<DetailItem icon={<ArrowUpCircle />} label='Update'>
												<Link
													to={`/servers/${server.id}/settings#general`}
													className='inline-flex items-center gap-1.5 rounded-full bg-accent px-2 py-0.5 text-xs font-medium text-accent-foreground hover:opacity-80'>
													<ArrowUpCircle className='size-3.5' />
													{availableUpdate.latestLabel} available
												</Link>
											</DetailItem>
										)}
										{server.ram != null && (
											<DetailItem icon={<MemoryStick />} label='Allocated RAM'>
												{formatRamSetting(server)}
											</DetailItem>
										)}
										{effectiveJavaRuntimeLabel && (
											<DetailItem icon={<Coffee />} label='Java runtime'>
												{effectiveJavaRuntimeLabel}
											</DetailItem>
										)}
										{shouldShowWorldAndBackupSizes && (
											<DetailItem icon={<Globe />} label='Worlds size'>
												{formatBytes(server.stats.worlds_size_bytes)}
											</DetailItem>
										)}
										{shouldShowWorldAndBackupSizes && (
											<DetailItem icon={<Archive />} label='Backups size'>
												{formatBytes(server.stats.backups_size_bytes)}
											</DetailItem>
										)}
										{createdDateText && (
											<DetailItem icon={<Clock />} label='Created'>
												{createdDateText}
											</DetailItem>
										)}
										{server.auto_restart && (
											<DetailItem icon={<RefreshCcw />} label='Auto-restart'>
												Enabled
											</DetailItem>
										)}
									</div>
								</m.div>
							)}
						</AnimatePresence>
					</div>
				)}
				{/* A warning, not a detail: shown even when Details is hidden. */}
				{shouldShowWorldAndBackupSizes && isBackupsNearStorageLimit && (
					<div className='flex items-center gap-2 text-sm text-yellow-700 dark:text-yellow-400'>
						<TriangleAlert className='size-4 shrink-0' />
						<p>
							Backups are using at least <span className='font-bold'>90%</span> of the storage limit.
						</p>
					</div>
				)}
			</CardContent>
		</Card>
	);
};

export default React.memo(ServerOverviewPanel);
