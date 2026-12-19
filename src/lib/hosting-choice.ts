/**
 * mserve.json `hosting_choice`: how the user said others will reach the server,
 * picked on the wizard's "How will others connect?" slide. Servers mserve didn't
 * create have none. The backend moves it when the tunnel or UPnP is toggled
 * later (see `support/mserve_config/hosting_choice.rs`).
 */
export type HostingChoice = 'tunnel' | 'port-forward' | 'local';

export const HOSTING_CHOICES: readonly HostingChoice[] = ['tunnel', 'port-forward', 'local'];

export const isHostingChoice = (value: unknown): value is HostingChoice =>
	typeof value === 'string' && (HOSTING_CHOICES as readonly string[]).includes(value);

/**
 * Whether the user picked a tunnel but it isn't on yet (no playit.gg account was
 * linked when the server was created). The "finish tunnel setup" prompt shows
 * until the tunnel is on or the choice moves elsewhere.
 */
export const isTunnelSetupPending = (tunnel: { hostingChoice: HostingChoice | null; enabled: boolean }) =>
	tunnel.hostingChoice === 'tunnel' && !tunnel.enabled;
