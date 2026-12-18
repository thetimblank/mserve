/** The wizard form: defaults, name checks and paths. */

import { type Server } from '@/data/servers';
import { type ModrinthVersion } from '@/lib/modrinth-service';
import { createDefaultServerSetupForm, type ServerSetupFormData } from '@/lib/mserve-sync';

export type PathValidationResult = {
	exists: boolean;
	isDirectory: boolean;
	isFile: boolean;
};

/** A Modrinth modpack version the user picked on the version slide. */
export type ModpackSelection = {
	projectId: string;
	slug: string;
	title: string;
	pageUrl: string;
	version: ModrinthVersion;
};

/**
 * The wizard's starting form. The EULA starts unaccepted: the Review slide's
 * checkbox is the user agreeing to it, so it can't come pre-ticked.
 */
export const createWizardForm = (): ServerSetupFormData => ({
	...createDefaultServerSetupForm(),
	auto_agree_eula: false,
});
export const DEFAULT_FORM = createWizardForm();

const sameArray = (left: string[], right: string[]) => {
	if (left.length !== right.length) return false;
	return left.every((value, index) => value === right[index]);
};

const normalizeName = (value: string) => value.trim().toLowerCase();

/** The server with this name (case-insensitive), if one exists. */
export const findServerByName = (servers: Pick<Server, 'name'>[], name: string) => {
	const normalized = normalizeName(name);
	if (!normalized) return null;
	return servers.find((server) => normalizeName(server.name) === normalized) ?? null;
};

/** Why a server name can't be used, or `null` when it's fine (before checking the disk). */
export const validateServerName = (name: string, servers: Pick<Server, 'name'>[]): string | null => {
	const trimmed = name.trim();
	if (!trimmed) return 'Enter a name for the server.';
	if (/[/\\]/.test(trimmed)) return "The name can't include / or \\.";
	const existing = findServerByName(servers, trimmed);
	if (existing) return `You already have a server named "${existing.name}".`;
	return null;
};

export const joinPath = (basePath: string, name: string) => {
	const base = basePath.trim();
	const trimmedName = name.trim();
	if (!base || !trimmedName) return '';
	if (base.endsWith('\\') || base.endsWith('/')) {
		return `${base}${trimmedName}`;
	}
	const separator = base.includes('\\') ? '\\' : '/';
	return `${base}${separator}${trimmedName}`;
};

export const isFormDirty = (form: ServerSetupFormData, serverName: string) => {
	if (serverName.trim().length > 0) return true;
	if (form.file !== DEFAULT_FORM.file) return true;
	if (form.ram !== DEFAULT_FORM.ram) return true;
	if (form.ram_mode !== DEFAULT_FORM.ram_mode) return true;
	if (form.auto_restart !== DEFAULT_FORM.auto_restart) return true;
	if (!sameArray(form.auto_backup, DEFAULT_FORM.auto_backup)) return true;
	if (form.auto_backup_interval !== DEFAULT_FORM.auto_backup_interval) return true;
	if (form.auto_agree_eula !== DEFAULT_FORM.auto_agree_eula) return true;
	if (form.java_installation !== DEFAULT_FORM.java_installation) return true;
	if (JSON.stringify(form.provider) !== JSON.stringify(DEFAULT_FORM.provider)) return true;
	return false;
};
