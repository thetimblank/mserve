/**
 * Registry of quick-help topics rendered by {@link file://./help-slideshow.tsx}.
 * Each topic is a short slide deck (Robinhood-style "learn" cards) opened from
 * a {@link file://./help-button.tsx} anywhere in the app. Big/advanced topics
 * additionally deep-link to their full interactive page via `learnMore`.
 */
import type { ReactNode } from 'react';
import {
	Archive,
	ArrowDownUp,
	BadgeCheck,
	Boxes,
	CalendarClock,
	Coffee,
	Cpu,
	Gauge,
	Globe,
	HardDrive,
	KeyRound,
	Layers,
	ListFilter,
	ListOrdered,
	Lock,
	MemoryStick,
	Network,
	Package,
	RefreshCcw,
	Rocket,
	Route,
	Save,
	Settings2,
	ShieldCheck,
	ThumbsUp,
	Timer,
	TrendingUp,
	Wifi,
	type LucideIcon,
} from 'lucide-react';

import { ConnectionAddresses } from './help-connection-addresses';

type HelpSlide = {
	icon: LucideIcon;
	title: string;
	/** Plain-text explanation (a one-liner, or the lead-in for `bullets`). */
	body?: string;
	/** Short, scannable facts rendered as a list below `body`. Prefer these over a long `body`. */
	bullets?: string[];
	/** Live/interactive content rendered below (or instead of) `body`. */
	content?: ReactNode;
};

export type HelpTopic = {
	title: string;
	slides: HelpSlide[];
	/** Optional deep-dive: a full interactive page for the topic. */
	learnMore?: { label: string; to: string };
};

export type HelpTopicId =
	| 'backups'
	| 'networks'
	| 'ram'
	| 'java'
	| 'auto-restart'
	| 'providers'
	| 'tunneling'
	| 'port-forwarding'
	| 'connecting';

export const HELP_TOPICS: Record<HelpTopicId, HelpTopic> = {
	backups: {
		title: 'Backups',
		slides: [
			{
				icon: Archive,
				title: 'Snapshots of your server',
				body: 'A backup is a full copy of your chosen server contents at a moment in time.',
				bullets: [
					'Restore any backup with one click if a world corrupts or an update goes wrong.',
					'mserve snapshots the current state first, so a restore is never destructive.',
				],
			},
			{
				icon: CalendarClock,
				title: 'Automatic backups',
				body: "Set these up in the server's Settings:",
				bullets: [
					'When the server starts',
					'When it stops',
					'On a timer while it runs',
					'Manual backups can be named, like "before 1.21 update".',
				],
			},
			{
				icon: Layers,
				title: 'Choose what gets saved',
				body: 'Backups capture your worlds (with their datapacks) by default. You can also include:',
				bullets: [
					'Plugins or mods, with their configs',
					'Core config files like server.properties and the whitelist',
					'Worlds in subfolders, except ones that look like copies',
				],
			},
			{
				icon: ListFilter,
				title: 'Smart retention',
				body: 'The smart policy keeps useful history without filling your disk:',
				bullets: [
					'Every backup from the last 2 days',
					'Older ones thinned to one per day, one per week, and one per month',
					'Count, age, and storage limits can cap it further',
				],
			},
			{
				icon: HardDrive,
				title: 'How much space backups get',
				body: 'The storage limit is suggested from the drive your server is on:',
				bullets: [
					'About 30% of the free space, between 5 and 200 GB',
					"Space other servers' backups may still need is set aside",
					'At least 20 GB (or 10% of the drive) always stays free',
				],
			},
			{
				icon: Lock,
				title: 'Lock what matters',
				body: 'Lock any backup and no policy or storage limit will ever remove it. Great for milestones like a finished build or a pre-update snapshot.',
			},
		],
	},
	networks: {
		title: 'Server networks',
		slides: [
			{
				icon: Network,
				title: 'Many servers, one address',
				body: 'A network puts several servers behind one proxy (Velocity or BungeeCord). Players connect to one address and move between servers without reconnecting.',
			},
			{
				icon: Route,
				title: 'Proxy and backends',
				bullets: [
					'The proxy is the front door: it owns the public port.',
					'Your normal servers become "backends" behind it.',
					'Add them on the proxy\'s Network tab. mserve sets their ports.',
				],
			},
			{
				icon: ListOrdered,
				title: 'Card order is the try order',
				bullets: [
					'Joining players go to the first listed server that is online.',
					'Drag a card, or use its handle with the keyboard, to reorder.',
					'Untick "In try list" to keep a server out of it.',
				],
			},
			{
				icon: KeyRound,
				title: 'Who checks accounts',
				bullets: [
					'The proxy checks accounts, so backends run with online-mode off.',
					'Backends only listen on this computer.',
					'Velocity proves players with a shared secret. BungeeCord has none.',
				],
			},
			{
				icon: Save,
				title: 'Saved as you change it',
				bullets: [
					'Changes go straight into the servers\' config files.',
					'A running server picks them up on its next start.',
					'"Pending" shows which servers to restart.',
				],
			},
			{
				icon: Rocket,
				title: 'Run it as one unit',
				bullets: [
					'Start all brings up the backends first, then the proxy.',
					'Stopping goes in reverse.',
					'Taking a server out of the network puts its own settings back.',
				],
			},
		],
	},
	ram: {
		title: 'Server memory (RAM)',
		slides: [
			{
				icon: MemoryStick,
				title: 'What memory means here',
				body: "The Java heap: the memory the Minecraft server itself can use. It's the biggest single factor in how many players and mods it handles smoothly.",
			},
			{
				icon: Gauge,
				title: 'Auto (recommended)',
				body: 'mserve picks the limit each time the server starts:',
				bullets: [
					'Sized from the server type, plugins or mods, and player slots',
					'Starts small and grows up to the limit only when needed',
					'Idle memory goes back to your PC (Java 12+)',
					'Leaves room for your system and other running servers',
				],
			},
			{
				icon: TrendingUp,
				title: 'It learns from each run',
				body: 'On Java 9+, mserve logs how much memory the server keeps after each cleanup (logs/mserve-gc.log) and adjusts the limit at the next start:',
				bullets: [
					'Raised after it ran out of memory or stayed above ~80% of the limit',
					'Lowered a step after 30+ minutes under ~30%',
					'Each change is explained in the console',
				],
			},
			{
				icon: Settings2,
				title: 'Picking it yourself',
				bullets: [
					'Small vanilla or Paper server: 2–4 GB',
					'Add roughly 1 GB per 10 extra players',
					'Modpacks: 6–8 GB or more',
					'Proxies: very little (512 MB–1 GB)',
				],
			},
			{
				icon: Cpu,
				title: "Don't give it everything",
				body: 'A fixed amount is reserved in full the moment the server starts. Leave a few GB for Windows/Linux and mserve: on a 16 GB machine, keeping all server heaps at or below ~10–12 GB total avoids swapping, which hurts far more than a smaller heap.',
			},
		],
	},
	java: {
		title: 'Java versions',
		slides: [
			{
				icon: Coffee,
				title: 'Minecraft runs on Java',
				body: 'Every server jar needs a Java runtime, and each Minecraft version has requirements:',
				bullets: ['1.21+ needs Java 21', '1.17–1.20 needs Java 17+', 'Older versions often need older Java'],
			},
			{
				icon: BadgeCheck,
				title: 'mserve handles it',
				body: 'Servers resolve a compatible installed Java automatically. If a start fails on the wrong version, mserve:',
				bullets: ['Steps down through your other runtimes', 'Or offers to download the right JDK for you'],
			},
			{
				icon: Settings2,
				title: 'Pin when you need to',
				body: 'You can pin a specific Java installation per server in its Settings, or set an app-wide default. When a fallback start succeeds, mserve remembers the working version for that server.',
			},
		],
		learnMore: { label: 'Open the full Java guide', to: '/java-guide' },
	},
	'auto-restart': {
		title: 'Auto restart',
		slides: [
			{
				icon: RefreshCcw,
				title: 'Back up after a crash',
				body: 'With auto restart on, mserve watches the server process. If it exits without you asking it to (a crash), the server is started again immediately.',
			},
			{
				icon: ShieldCheck,
				title: 'Intentional stops are respected',
				body: 'Stopping from the UI, the terminal ("stop"), or a restart never triggers an extra start. Only unexpected exits do.',
			},
			{
				icon: Timer,
				title: 'Pairs well with backups',
				body: 'Enable "backup on stop" too: a crash then produces a snapshot before the restart, so whatever caused it can be rolled back.',
			},
		],
	},
	providers: {
		title: 'Server types (providers)',
		slides: [
			{
				icon: Boxes,
				title: 'What is a provider?',
				body: 'The provider is the server software that runs your world:',
				bullets: [
					"Vanilla: Mojang's original",
					'Paper: a faster fork with plugin support',
					'Fabric, Forge, NeoForge: load mods',
				],
			},
			{
				icon: Package,
				title: 'Plugins vs. mods',
				bullets: [
					'Plugins (Paper/Spigot/Folia) extend the server only. Players join with a normal client.',
					"Mods (Fabric/Forge/NeoForge) change the game itself and usually must be installed on every player's client too.",
				],
			},
			{
				icon: Globe,
				title: 'Proxies are special',
				body: "Velocity and BungeeCord don't host worlds at all. They route players between servers in a network, which is why proxy servers have no worlds, datapacks, or backups tabs.",
			},
			{
				icon: ThumbsUp,
				title: 'Not sure? Pick Paper',
				body: 'Paper on the latest Minecraft version is the best default: fast, stable, compatible with vanilla worlds, and ready for plugins whenever you want them.',
			},
		],
	},
	tunneling: {
		title: 'Public tunneling',
		slides: [
			{
				icon: Wifi,
				title: 'Share without port forwarding',
				body: 'Tunneling (via playit.gg) gives your server a public address that friends can join from anywhere.',
				bullets: [
					'No router settings',
					'Works where forwarding is blocked (CGNAT, dorms, apartments)',
					'Your home IP stays hidden',
				],
			},
			{
				icon: ArrowDownUp,
				title: 'How it works',
				body: "A lightweight agent inside mserve keeps an outbound connection to the playit network. Player traffic enters through playit's servers and rides that connection back to you.",
			},
			{
				icon: Timer,
				title: 'The trade-offs',
				bullets: [
					'A bit more ping, depending on the nearest playit location',
					'Depends on playit.gg being up and on your account',
					"Players show up with a local address, so IP bans don't work (ban by name)",
				],
			},
			{
				icon: ShieldCheck,
				title: 'One account, per-server tunnels',
				body: 'Claim your free playit account once in mserve, then flip the tunnel switch on any server. The public address stays the same across restarts.',
			},
		],
		learnMore: { label: 'Open the hosting setup', to: '/setup' },
	},
	'port-forwarding': {
		title: 'Hosting & ports',
		slides: [
			{
				icon: Globe,
				title: 'Why ports matter',
				body: 'Friends outside your home network can only reach your server if its port (default 25565) is reachable from the internet. You can skip forwarding only when:',
				bullets: [
					'Everyone is on your Wi-Fi or home network (they use the local IP)',
					'You use a tunnel',
					'Your router opens ports on its own (UPnP), which the Minecraft server does not ask for',
				],
			},
			{
				icon: ArrowDownUp,
				title: 'Two ways in',
				bullets: [
					'Port forwarding: the classic route. Fast and direct, but needs router access and shares your IP.',
					'Tunneling: no router setup and hides your IP, at the cost of a small detour.',
				],
			},
			{
				icon: Route,
				title: 'What to forward',
				bullets: [
					'Port 25565 (or your server port), protocol TCP, incoming',
					"Point it at this PC's local IP, and reserve that IP in the router (DHCP reservation)",
				],
			},
			{
				icon: Network,
				title: 'When forwarding cannot work',
				body: 'Behind CGNAT (common on 5G home internet, Starlink and some fiber), your provider shares one public IP between many homes, so a forward never receives players. Use a tunnel.',
			},
			{
				icon: ShieldCheck,
				title: 'Firewall too',
				body: "Your OS firewall must also allow the port. mserve's hosting setup can create the firewall rule for you on Windows and Linux.",
			},
		],
		learnMore: { label: 'Open the hosting setup', to: '/setup' },
	},
	connecting: {
		title: 'Connecting to your server',
		slides: [
			{
				icon: Wifi,
				title: "Why can't people connect?",
				body: "It almost always comes down to one thing: the address your friend is using isn't reachable from where they are. Which address works depends on whether they're on your network or out on the internet.",
			},
			{
				icon: Network,
				title: 'Local IP vs. public IP',
				bullets: [
					'Local IP: only works for devices on the same Wi-Fi/network as this computer. Great for family or roommates.',
					'Public IP: how the internet sees you. It only works once the port is forwarded or a tunnel is running.',
				],
			},
			{
				icon: Globe,
				title: 'Your addresses',
				body: "Here's what to share, blurred by default. Local for people on your network, public for everyone else.",
				content: <ConnectionAddresses />,
			},
			{
				icon: ArrowDownUp,
				title: 'Two ways to open your server',
				body: 'Either one lets outside friends in:',
				bullets: [
					'Port forwarding: direct and fast, but needs router access and exposes your public IP.',
					'Tunneling (playit.gg): no router setup and hides your IP, at the cost of a small routing detour.',
				],
			},
			{
				icon: ShieldCheck,
				title: 'Still stuck?',
				body: 'Check that:',
				bullets: [
					'The server is actually online',
					'The port forward (TCP, to this PC) or the tunnel is set up, and your OS firewall allows the port',
					'Your friend uses the address that matches where they are (local or public)',
					'Behind CGNAT, only a tunnel works',
				],
			},
		],
		learnMore: { label: 'Open the full hosting guide', to: '/setup' },
	},
};
