import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { Loader, Save, Trash } from 'lucide-react';
import { toast } from 'sonner';
import { isStoppedStatus, type Server, useServers } from '@/data/servers';
import { useUser } from '@/data/user';
import { Button } from '@/components/ui/button';
import { type Provider, type TelemetryKey } from '@/lib/mserve-schema';
import { getDefaultProviderCommandSupport } from '@/lib/server-provider-capabilities';
import { createProvider } from '@/lib/server-provider';
import { type JavaRuntimeInfo } from '@/lib/java-runtime-service';
import { type JavaResolution, javaResolutionLabel, resolveServerJavaExecutable } from '@/lib/java-resolution';
import { getServerNameFromDirectory } from '@/lib/mserve-server-mapper';
import {
	buildServerRunCommandPreview,
	buildSettingsFormFromServer,
	buildUpdateServerSettingsPayload,
	formatCustomFlagsInput,
	resolveNewDirectory,
} from '@/pages/server/server-utils';
import type { ServerSettingsForm, UpdateServerSettingsResult } from '@/pages/server/server-types';
import { useAutoRamPlan } from '@/hooks/use-auto-ram-plan';
import { type DownloadedJarSelection } from '@/components/jar-browser/jar-download-modal';
import { getErrorMessage } from '@/lib/utils';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { isJvmRunningStatus, overlayPendingOnServer, PENDING_SAVE_MESSAGE } from '@/lib/pending-settings';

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
	pickNewDirectory: () => Promise<void>;
	providerCommandSupport: ReturnType<typeof getDefaultProviderCommandSupport>;
	runCommandPreview: string;
	javaResolution: JavaResolution;
	effectiveJavaRuntimeLabel: string | null;
	settingsError: string | null;
	isFormLocked: boolean;
	/** The page is busy with something else (an action on the server): nothing may be edited. */
	isBusy: boolean;
	isSaving: boolean;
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
	const [isSaving, setIsSaving] = React.useState(false);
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
	// The baseline the form was last reset to. Until the reset below catches up
	// with a new baseline (pending settings loading in, a save), the form still
	// holds the old one, which is no unsaved edit.
	const [resetBaselineKey, setResetBaselineKey] = React.useState<string | null>(null);

	const serverId = server.id;
	const unsavedToastId = React.useMemo(() => `server-settings-unsaved-${serverId}`, [serverId]);
	const providerCommandSupport = React.useMemo(
		() => getDefaultProviderCommandSupport(settingsForm.provider.name),
		[settingsForm.provider.name],
	);
	const isOffline = isStoppedStatus(server.status);
	const isJvmRunning = isJvmRunningStatus(server.status);
	// Edits save in every state: while a JVM runs they are staged for the next start.
	const isFormLocked = Boolean(disabled || isSaving);

	const hasUnsavedChanges = React.useMemo(
		() => resetBaselineKey === baselineKey && settingsFormKey(server.directory, settingsForm) !== baselineKey,
		[baselineKey, resetBaselineKey, server.directory, settingsForm],
	);

	const resetToBaseline = React.useCallback(() => {
		const baseline = baselineRef.current;
		setSettingsForm(baseline);
		setCustomFlagsDraft(formatCustomFlagsInput(baseline.custom_flags));
		setJdkVersionsDraft(baseline.provider.jdk_versions.join(', '));
		setSettingsError(null);
	}, []);

	React.useEffect(() => {
		resetToBaseline();
		setResetBaselineKey(baselineKey);
	}, [baselineKey, resetToBaseline]);

	React.useEffect(() => {
		return () => {
			toast.dismiss(unsavedToastId);
		};
	}, [unsavedToastId]);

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

	const pickSwapJarFile = React.useCallback(async () => {
		try {
			const selected = await openDialog({
				directory: false,
				multiple: false,
				filters: [{ extensions: ['jar'], name: 'Jar Files' }],
				title: 'Choose jar file to swap with server jar',
			});

			if (typeof selected === 'string') {
				updateSettingsField('jar_swap_path', selected);
				setSettingsError(null);
			}
		} catch (err) {
			const message = getErrorMessage(err, 'Could not open file picker.');
			setSettingsError(message);
		}
	}, [updateSettingsField]);

	const handleProviderJarDownloaded = React.useCallback(
		(selection: DownloadedJarSelection) => {
			// The downloaded jar is swapped into the server directory, which keeps
			// the existing jar filename — only the contents and provider metadata
			// (version, jdk, stability, …) change.
			updateSettingsField('jar_swap_path', selection.filePath);
			updateProvider((prev) => ({ ...selection.provider, file: prev.file }));
			setJdkVersionsDraft(selection.provider.jdk_versions.join(', '));
			setSettingsError(null);
			toast.success(`Selected ${selection.selectionLabel}. Save to apply the update.`);
		},
		[updateProvider, updateSettingsField],
	);

	const pickNewDirectory = React.useCallback(async () => {
		try {
			const selected = await openDialog({
				directory: true,
				multiple: false,
				title: 'Choose new server directory location',
			});

			if (typeof selected === 'string') {
				updateSettingsField('new_directory', selected);
				setSettingsError(null);
			}
		} catch (err) {
			const message = getErrorMessage(err, 'Could not open directory picker.');
			setSettingsError(message);
		}
	}, [updateSettingsField]);

	const handleResetSettingsForm = React.useCallback(() => {
		resetToBaseline();
		toast.dismiss(unsavedToastId);
	}, [resetToBaseline, unsavedToastId]);

	const handleSaveSettings = React.useCallback(async () => {
		if (isFormLocked) return;

		// Automatic stays automatic (empty java_installation). The runtime is
		// resolved at start time from the live compatibility matrix + detected
		// runtimes, so there's no need to bake a path in here.
		const payload = buildUpdateServerSettingsPayload(server.directory, settingsForm);
		payload.new_directory = resolveNewDirectory(payload, server.directory);

		setSettingsError(null);
		setIsSaving(true);
		try {
			const savePromise = invoke<UpdateServerSettingsResult>('update_server_settings', { payload });
			toast.promise(savePromise, {
				loading: 'Saving server settings...',
				success: (result) => (result.staged ? PENDING_SAVE_MESSAGE : 'Server settings updated'),
				error: (err) => getErrorMessage(err, 'Failed to update server settings.'),
			});
			const result = await savePromise;
			// Staged, or (saved directly) the pending set applied first: the
			// baseline the form resets to changes either way.
			await refreshPending();

			if (result.staged) {
				setSettingsForm((prev) => ({ ...prev, jar_swap_path: '' }));
				toast.dismiss(unsavedToastId);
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

			setSettingsForm((prev) => ({
				...prev,
				jar_swap_path: '',
				new_directory: result.directory,
			}));
			toast.dismiss(unsavedToastId);
			await onSaved?.();
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to update server settings.');
			setSettingsError(message);
		} finally {
			setIsSaving(false);
		}
	}, [
		isFormLocked,
		onSaved,
		refreshPending,
		server.directory,
		serverId,
		settingsForm,
		unsavedToastId,
		updateServer,
	]);

	React.useEffect(() => {
		if (isFormLocked || !hasUnsavedChanges) {
			toast.dismiss(unsavedToastId);
			return;
		}

		toast('You have unsaved changes', {
			id: unsavedToastId,
			duration: Number.POSITIVE_INFINITY,
			dismissible: false,
			style: {
				'--width': 'min(32rem, calc(100vw - 2rem))',
			} as React.CSSProperties,
			action: (
				<div className='ml-auto flex items-center gap-2'>
					<Button type='button' variant='destructive-secondary' onClick={handleResetSettingsForm}>
						<Trash className='size-4' /> Reset
					</Button>
					<Button type='button' onClick={handleSaveSettings}>
						{isSaving ? <Loader className='animate-spin size-4' /> : <Save className='size-4' />}
						{isSaving ? 'Saving...' : 'Save properties'}
					</Button>
				</div>
			),
		});
	}, [
		handleResetSettingsForm,
		handleSaveSettings,
		hasUnsavedChanges,
		isFormLocked,
		isSaving,
		unsavedToastId,
	]);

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
		pickNewDirectory,
		providerCommandSupport,
		runCommandPreview,
		javaResolution,
		effectiveJavaRuntimeLabel,
		settingsError,
		isFormLocked,
		isBusy: Boolean(disabled),
		isSaving,
		isOffline,
		isJvmRunning,
		baselineForm,
		onManualSync,
	};

	return <EditServerSettingsContext.Provider value={value}>{children}</EditServerSettingsContext.Provider>;
};
