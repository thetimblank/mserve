import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { toast } from 'sonner';
import { isStoppedStatus, type Server, useServers } from '@/data/servers';
import { useUser } from '@/data/user';
import { type Provider, type TelemetryKey } from '@/lib/mserve-schema';
import { getDefaultProviderCommandSupport } from '@/lib/server-provider-capabilities';
import { createProvider } from '@/lib/server-provider';
import { type JavaRuntimeInfo } from '@/lib/java-runtime-service';
import { type JavaResolution, javaResolutionLabel, resolveServerJavaExecutable } from '@/lib/java-resolution';
import { getServerNameFromDirectory } from '@/lib/mserve-server-mapper';
import { parseJdkVersions } from '@/lib/java-compatibility';
import {
	buildServerRunCommandPreview,
	buildSettingsFormFromServer,
	buildUpdateServerSettingsPayload,
	formatCustomFlagsInput,
	parseCustomFlagsInput,
	resolveNewDirectory,
} from '@/pages/server/server-utils';
import type { ServerSettingsForm, UpdateServerSettingsResult } from '@/pages/server/server-types';
import { useAutoRamPlan } from '@/hooks/use-auto-ram-plan';
import { type DownloadedJarSelection } from '@/components/jar-browser/jar-download-modal';
import { getErrorMessage } from '@/lib/utils';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { isJvmRunningStatus, overlayPendingOnServer } from '@/lib/pending-settings';
import { type AutoSaveStatus, useAutoSave } from '@/hooks/use-auto-save';

/**
 * What saving `form` would write, so two forms that save the same compare equal.
 * The sleep fields are left out: the Sleep section saves them on its own (also
 * while the server runs), so changing them never marks this form unsaved or
 * resets edits made elsewhere on it.
 */
const settingsFormKey = (directory: string, form: ServerSettingsForm) => {
	const payload = buildUpdateServerSettingsPayload(directory, form);
	payload.new_directory = resolveNewDirectory(payload, directory);
	const { sleep_enabled, sleep_idle_minutes, sleep_motd, ...saved } = payload;
	return JSON.stringify(saved);
};

/**
 * Every field the form saves (the folder and a jar to swap included), whatever
 * the server's directory: equal keys mean the form holds no edit made since.
 */
const settingsEditKey = (form: ServerSettingsForm) => {
	const { sleep_enabled, sleep_idle_minutes, sleep_motd, ...saved } = buildUpdateServerSettingsPayload('', form);
	return JSON.stringify(saved);
};

const sameList = <T,>(left: readonly T[], right: readonly T[]) =>
	left.length === right.length && left.every((item, index) => item === right[index]);

const parentDirectory = (directory: string) =>
	directory.slice(0, Math.max(directory.lastIndexOf('/'), directory.lastIndexOf('\\')) + 1);

type EditServerSettingsContextValue = {
	server: Server;
	javaRuntimes: JavaRuntimeInfo[];
	globalJavaDefault: string;
	settingsForm: ServerSettingsForm;
	customFlagsDraft: string;
	setCustomFlagsDraft: React.Dispatch<React.SetStateAction<string>>;
	jdkVersionsDraft: string;
	setJdkVersionsDraft: React.Dispatch<React.SetStateAction<string>>;
	isJarModalOpen: boolean;
	setIsJarModalOpen: React.Dispatch<React.SetStateAction<boolean>>;
	updateSettingsField: <K extends keyof ServerSettingsForm>(key: K, value: ServerSettingsForm[K]) => void;
	updateProvider: (updater: (provider: Provider) => Provider) => void;
	toggleSupportedTelemetry: (key: TelemetryKey, enabled: boolean) => void;
	handleProviderJarDownloaded: (selection: DownloadedJarSelection) => void;
	pickSwapJarFile: () => Promise<void>;
	/** Swaps in the jar at `path` now (staged while the server runs). */
	swapJarFromPath: (path: string) => void;
	/** Renames or moves the server folder to `directory` now. */
	moveServerDirectory: (directory: string) => void;
	providerCommandSupport: ReturnType<typeof getDefaultProviderCommandSupport>;
	runCommandPreview: string;
	javaResolution: JavaResolution;
	effectiveJavaRuntimeLabel: string | null;
	settingsError: string | null;
	isFormLocked: boolean;
	/** The page is busy with something else (an action on the server): nothing may be edited. */
	isBusy: boolean;
	isSaving: boolean;
	/** The form's auto-save, shown next to the page title. */
	saveStatus: AutoSaveStatus;
	/** Tries the form's failed save again. */
	retrySave: () => void;
	/** Offline or crashed. Renaming, moving and syncing mserve.json need it. */
	isOffline: boolean;
	/** A JVM runs: saves are staged and apply on the next start. */
	isJvmRunning: boolean;
	/** The saved settings with the pending ones in place: what the form resets to. */
	baselineForm: ServerSettingsForm;
	onManualSync?: () => void;
};

const EditServerSettingsContext = React.createContext<EditServerSettingsContextValue | null>(null);

export const useEditServerSettings =(): EditServerSettingsContextValue => {
	const context = React.useContext(EditServerSettingsContext);
	if (!context) {
		throw new Error('useEditServerSettings must be used within an EditServerSettingsProvider.');
	}
	return context;
};

type EditServerSettingsProviderProps = {
	server: Server;
	javaRuntimes: JavaRuntimeInfo[];
	disabled?: boolean;
	onSaved?: () => Promise<void> | void;
	onManualSync?: () => void;
	children: React.ReactNode;
};

export const EditServerSettingsProvider: React.FC<EditServerSettingsProviderProps> = ({
	server,
	javaRuntimes,
	disabled,
	onSaved,
	onManualSync,
	children,
}) => {
	const { updateServer } = useServers();
	const { user } = useUser();
	const { pending, refresh: refreshPending } = usePendingSettings();
	const [settingsError, setSettingsError] = React.useState<string | null>(null);
	const [customFlagsDraft, setCustomFlagsDraft] = React.useState('');
	const [jdkVersionsDraft, setJdkVersionsDraft] = React.useState('21');
	const [isJarModalOpen, setIsJarModalOpen] = React.useState(false);
	// The saved settings, with the pending ones (saved while the server ran) in
	// their place. `server` changes on every telemetry sample, so key the reset
	// on what would be saved rather than on object identity.
	const baselineForm = React.useMemo(
		() => buildSettingsFormFromServer(overlayPendingOnServer(server, pending)),
		[pending, server],
	);
	const baselineKey = React.useMemo(
		() => settingsFormKey(server.directory, baselineForm),
		[baselineForm, server.directory],
	);
	const baselineRef = React.useRef(baselineForm);
	baselineRef.current = baselineForm;
	const [settingsForm, setSettingsForm] = React.useState<ServerSettingsForm>(baselineForm);
	// The baseline the form was last synced to. Until the effect below catches up
	// with a new baseline (pending settings loading in, a save), the form still
	// holds the old one, which is no unsaved edit.
	const [resetBaselineKey, setResetBaselineKey] = React.useState<string | null>(null);

	const formKey = React.useMemo(
		() => settingsFormKey(server.directory, settingsForm),
		[server.directory, settingsForm],
	);
	const formRef = React.useRef(settingsForm);
	formRef.current = settingsForm;
	// The edits of the baseline last synced and of the last save sent: a form that
	// still matches one of them has no edit the next baseline would wipe.
	const syncedEditKeyRef = React.useRef<string | null>(null);
	const sentEditKeyRef = React.useRef<string | null>(null);

	const serverId = server.id;
	const providerCommandSupport = React.useMemo(
		() => getDefaultProviderCommandSupport(settingsForm.provider.name),
		[settingsForm.provider.name],
	);
	const isOffline = isStoppedStatus(server.status);
	const isJvmRunning = isJvmRunningStatus(server.status);
	// Edits save in every state: while a JVM runs they are staged for the next
	// start. A save in progress doesn't lock the form, which would take the focus
	// from the field being typed in.
	const isFormLocked = Boolean(disabled);

	const hasUnsavedChanges = resetBaselineKey === baselineKey && formKey !== baselineKey;

	const resetToBaseline = React.useCallback(() => {
		const baseline = baselineRef.current;
		setSettingsForm(baseline);
		// A draft that already reads as the baseline keeps its text: a save landing
		// mid-typing must not eat the newline or comma just typed.
		setCustomFlagsDraft((draft) =>
			sameList(parseCustomFlagsInput(draft), baseline.custom_flags)
				? draft
				: formatCustomFlagsInput(baseline.custom_flags),
		);
		setJdkVersionsDraft((draft) =>
			sameList(parseJdkVersions(draft), baseline.provider.jdk_versions)
				? draft
				: baseline.provider.jdk_versions.join(', '),
		);
		setSettingsError(null);
	}, []);

	// A new baseline (a save landing, pending settings changing, a sync from disk)
	// replaces the form, unless it holds edits made since, which save next.
	React.useEffect(() => {
		const editKey = settingsEditKey(formRef.current);
		const hasNewerEdits =
			syncedEditKeyRef.current !== null &&
			editKey !== syncedEditKeyRef.current &&
			editKey !== sentEditKeyRef.current;
		syncedEditKeyRef.current = settingsEditKey(baselineRef.current);
		if (!hasNewerEdits) resetToBaseline();
		setResetBaselineKey(baselineKey);
	}, [baselineKey, resetToBaseline]);

	const updateSettingsField = React.useCallback(
		<K extends keyof ServerSettingsForm>(key: K, value: ServerSettingsForm[K]) => {
			setSettingsForm((prev) => ({ ...prev, [key]: value }));
		},
		[],
	);

	const updateProvider = React.useCallback((updater: (provider: Provider) => Provider) => {
		setSettingsForm((prev) => ({
			...prev,
			provider: updater(prev.provider),
		}));
	}, []);

	const toggleSupportedTelemetry = React.useCallback(
		(key: TelemetryKey, enabled: boolean) => {
			updateProvider((provider) => {
				const next = new Set(provider.supported_telemetry);
				if (enabled) {
					next.add(key);
				} else {
					next.delete(key);
				}
				return {
					...provider,
					supported_telemetry: Array.from(next),
				};
			});
		},
		[updateProvider],
	);

	const saveSettings = React.useCallback(async () => {
		// Automatic stays automatic (empty java_installation). The runtime is
		// resolved at start time from the live compatibility matrix + detected
		// runtimes, so there's no need to bake a path in here.
		const form = formRef.current;
		const payload = buildUpdateServerSettingsPayload(server.directory, form);
		payload.new_directory = resolveNewDirectory(payload, server.directory);
		const movesFolder = Boolean(payload.new_directory);
		const swapsJar = Boolean(payload.jar_swap_path?.trim());

		setSettingsError(null);
		sentEditKeyRef.current = settingsEditKey(form);
		// Clears what this save carried out (the jar to swap, the folder to move
		// to), but not one asked for again while it ran: that one saves next.
		const settleExplicitFields = (directory: string) => {
			const settled = { ...form, jar_swap_path: '', new_directory: directory };
			sentEditKeyRef.current = settingsEditKey(settled);
			setSettingsForm((prev) => ({
				...prev,
				jar_swap_path: prev.jar_swap_path === form.jar_swap_path ? '' : prev.jar_swap_path,
				new_directory: prev.new_directory === form.new_directory ? directory : prev.new_directory,
			}));
		};
		try {
			const result = await invoke<UpdateServerSettingsResult>('update_server_settings', { payload });
			// Staged, or (saved directly) the pending set applied first: the
			// baseline the form syncs to changes either way.
			await refreshPending();

			// Renaming, moving and swapping are actions the user asked for: say they happened.
			if (swapsJar) {
				toast.success(result.staged ? 'The new jar is swapped in on the next start.' : 'Server jar swapped.');
			} else if (movesFolder) {
				const renamed = parentDirectory(result.directory) === parentDirectory(server.directory);
				toast.success(renamed ? 'Server renamed.' : 'Server folder moved.');
			}

			if (result.staged) {
				settleExplicitFields(form.new_directory);
				return;
			}

			updateServer(serverId, {
				directory: result.directory,
				name: getServerNameFromDirectory(result.directory),
				file: result.file,
				ram: payload.ram,
				ram_mode: payload.ram_mode,
				storage_limit: payload.storage_limit,
				auto_backup: payload.auto_backup,
				auto_backup_interval: payload.auto_backup_interval,
				auto_restart: payload.auto_restart,
				sleep_enabled: payload.sleep_enabled,
				sleep_idle_minutes: payload.sleep_idle_minutes,
				sleep_motd: payload.sleep_motd,
				java_installation: payload.java_installation,
				custom_flags: payload.custom_flags,
				provider: createProvider(result.provider, { file: result.file }),
				telemetry_host: result.telemetryHost,
				telemetry_port: result.telemetryPort,
			});

			settleExplicitFields(result.directory);
			await onSaved?.();
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to update server settings.');
			setSettingsError(message);
			toast.error(message);
			// A rename, move or swap that failed is not retried with every later
			// edit, and a downloaded jar's version doesn't stay without its jar.
			if (movesFolder || swapsJar) {
				const baseline = baselineRef.current;
				setSettingsForm((prev) => ({
					...prev,
					jar_swap_path: '',
					new_directory: server.directory,
					provider: swapsJar ? baseline.provider : prev.provider,
				}));
				if (swapsJar) setJdkVersionsDraft(baseline.provider.jdk_versions.join(', '));
			}
			throw err;
		}
	}, [onSaved, refreshPending, server.directory, serverId, updateServer]);

	const { status: saveStatus, flush, retry: retrySave } = useAutoSave({
		changeKey: formKey,
		isDirty: hasUnsavedChanges,
		enabled: !isFormLocked,
		save: saveSettings,
		onAbandoned: (err) =>
			toast.error(`Server settings were not saved. ${getErrorMessage(err, 'The change could not be saved.')}`),
	});

	const swapJarFromPath = React.useCallback(
		(path: string) => {
			const trimmed = path.trim();
			if (!trimmed) return;
			updateSettingsField('jar_swap_path', trimmed);
			setSettingsError(null);
			flush();
		},
		[flush, updateSettingsField],
	);

	const moveServerDirectory = React.useCallback(
		(directory: string) => {
			const trimmed = directory.trim();
			if (!trimmed || trimmed === server.directory) return;
			updateSettingsField('new_directory', trimmed);
			setSettingsError(null);
			flush();
		},
		[flush, server.directory, updateSettingsField],
	);

	const pickSwapJarFile = React.useCallback(async () => {
		try {
			const selected = await openDialog({
				directory: false,
				multiple: false,
				filters: [{ extensions: ['jar'], name: 'Jar Files' }],
				title: 'Choose jar file to swap with server jar',
			});

			if (typeof selected === 'string') swapJarFromPath(selected);
		} catch (err) {
			const message = getErrorMessage(err, 'Could not open file picker.');
			setSettingsError(message);
		}
	}, [swapJarFromPath]);

	const handleProviderJarDownloaded = React.useCallback(
		(selection: DownloadedJarSelection) => {
			// The downloaded jar is swapped into the server directory, which keeps
			// the existing jar filename: only the contents and provider metadata
			// (version, jdk, stability, …) change. Both save together, now.
			updateProvider((prev) => ({ ...selection.provider, file: prev.file }));
			setJdkVersionsDraft(selection.provider.jdk_versions.join(', '));
			swapJarFromPath(selection.filePath);
		},
		[swapJarFromPath, updateProvider],
	);

	const javaResolution = React.useMemo(
		() =>
			resolveServerJavaExecutable({
				provider: settingsForm.provider,
				javaInstallation: settingsForm.java_installation,
				globalDefault: user.java_installation_default,
				runtimes: javaRuntimes,
			}),
		[javaRuntimes, settingsForm.java_installation, settingsForm.provider, user.java_installation_default],
	);
	const effectiveJavaRuntimeLabel = javaResolutionLabel(javaResolution);
	const autoRamPlan = useAutoRamPlan({
		directory: server.directory,
		provider: settingsForm.provider.name,
		enabled: settingsForm.ram_mode === 'auto',
	});
	const runCommandPreview = React.useMemo(
		() =>
			buildServerRunCommandPreview({
				ram: settingsForm.ram,
				auto_heap: settingsForm.ram_mode === 'auto' ? autoRamPlan : null,
				file: server.file,
				custom_flags: settingsForm.custom_flags,
				java_executable: javaResolution.status === 'resolved' ? javaResolution.executablePath : undefined,
			}),
		[autoRamPlan, javaResolution, server.file, settingsForm.custom_flags, settingsForm.ram, settingsForm.ram_mode],
	);

	const value: EditServerSettingsContextValue = {
		server,
		javaRuntimes,
		globalJavaDefault: user.java_installation_default,
		settingsForm,
		customFlagsDraft,
		setCustomFlagsDraft,
		jdkVersionsDraft,
		setJdkVersionsDraft,
		isJarModalOpen,
		setIsJarModalOpen,
		updateSettingsField,
		updateProvider,
		toggleSupportedTelemetry,
		handleProviderJarDownloaded,
		pickSwapJarFile,
		swapJarFromPath,
		moveServerDirectory,
		providerCommandSupport,
		runCommandPreview,
		javaResolution,
		effectiveJavaRuntimeLabel,
		settingsError,
		isFormLocked,
		isBusy: Boolean(disabled),
		isSaving: saveStatus === 'saving',
		saveStatus,
		retrySave: () => void retrySave(),
		isOffline,
		isJvmRunning,
		baselineForm,
		onManualSync,
	};

	return (
		<EditServerSettingsContext.Provider value={value}>
			{/* Leaving a field saves what was typed in it. */}
			<div className='contents' onBlur={flush}>
				{children}
			</div>
		</EditServerSettingsContext.Provider>
	);
};
