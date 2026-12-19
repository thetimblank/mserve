import { invoke } from '@tauri-apps/api/core';

/** Where a resolved profile came from (see `support/player_profiles.rs`). */
export type PlayerProfileSource = 'usercache' | 'offline' | 'mojang';

/** `unknown`: no such account. `lookup-failed`: Mojang couldn't be asked (network, rate limit). */
export type PlayerProfileStatus = 'found' | 'unknown' | 'invalid' | 'lookup-failed';

export type ResolvedPlayerProfile = {
	/** The name as it was asked for. */
	query: string;
	status: PlayerProfileStatus;
	/** Canonical spelling, when found. */
	name: string | null;
	/** Dashed UUID, when found. */
	uuid: string | null;
	source: PlayerProfileSource | null;
	/** User-readable reason, when not found. */
	error: string | null;
};

/**
 * The canonical name + UUID for each name, in order: the server's usercache, the
 * offline UUID (offline server not behind a forwarding proxy), then Mojang.
 */
export const resolvePlayerProfiles = (directory: string, names: string[]) =>
	invoke<ResolvedPlayerProfile[]>('resolve_player_profiles', { directory, names });
