import * as React from 'react';
import { CircleHelp } from 'lucide-react';
import { SegmentedControl, type SegmentedControlOption } from '@/components/ui/segmented-control';
import {
	fetchJarRows,
	getJarTabs,
	isStableJarStability,
	type JarTab,
	type JarVersionRow,
} from '@/lib/jar-download-service';
import type { ProviderName } from '@/lib/mserve-schema';
import { getProviderDescriptor } from '@/lib/server-provider';
import { getErrorMessage } from '@/lib/utils';
import JarVersionSelectorPane from './jar-version-selector-pane';

type JarBrowserProps = {
	/**
	 * Locks the picker to one provider: its tab is fixed (no tab control) and only
	 * its versions are listed. Omit to browse every provider by tab.
	 */
	provider?: ProviderName;
	selectedRowId: string | null;
	/**
	 * A row to select once the rows first load (read on mount only). Its release
	 * channel is shown even when the filters would hide it by default.
	 */
	preselectRow?: JarVersionRow | null;
	/** Must keep one identity: the pane clears the selection through it. */
	onSelectRow: (row: JarVersionRow | null) => void;
	onTabChange?: (tab: JarTab) => void;
	onLoadingChange?: (isLoading: boolean) => void;
	onLoadError: (message: string) => void;
	disabled?: boolean;
	installedMajors?: number[];
	isCheckingJavaCompatibility?: boolean;
};

/**
 * Server-jar picker: provider tabs over a filterable version list, loaded from
 * the backend. Shared by the create wizard (locked to the provider picked on
 * the previous slide) and the jar-swap dialog. The list
 * stays mounted while rows reload, so its filters survive (turning on unstable
 * builds triggers a reload).
 */
const JarBrowser: React.FC<JarBrowserProps> = ({
	provider,
	selectedRowId,
	preselectRow = null,
	onSelectRow,
	onTabChange,
	onLoadingChange,
	onLoadError,
	disabled = false,
	installedMajors,
	isCheckingJavaCompatibility,
}) => {
	const tabOptions = React.useMemo<SegmentedControlOption<JarTab>[]>(
		() =>
			getJarTabs().map((tab) => ({
				value: tab.id,
				label: (
					<>
						{tab.label}
						<CircleHelp aria-hidden className='size-4 opacity-60' />
					</>
				),
				ariaLabel: tab.label,
				tooltip: tab.description,
			})),
		[],
	);
	const lockedTab = provider ? getProviderDescriptor(provider)?.tab : undefined;
	const [selectedTab, setActiveTab] = React.useState<JarTab>('plugin');
	const activeTab = lockedTab ?? selectedTab;
	// Taken once: a later pick must not be overridden by the first load's preselection.
	const pendingPreselectRef = React.useRef(preselectRow);
	const [includeUnstable, setIncludeUnstable] = React.useState(
		() => preselectRow !== null && !isStableJarStability(preselectRow.stability),
	);
	const [rows, setRows] = React.useState<JarVersionRow[]>([]);
	const [isLoading, setIsLoading] = React.useState(false);

	const callbacksRef = React.useRef({ onSelectRow, onTabChange, onLoadingChange, onLoadError });
	callbacksRef.current = { onSelectRow, onTabChange, onLoadingChange, onLoadError };

	// Reported from here (not the click) so the parent also learns the tab a
	// fresh mount starts on.
	React.useEffect(() => {
		callbacksRef.current.onTabChange?.(activeTab);
	}, [activeTab]);

	React.useEffect(() => {
		let cancelled = false;
		setIsLoading(true);
		callbacksRef.current.onLoadingChange?.(true);
		callbacksRef.current.onSelectRow(null);

		void fetchJarRows(activeTab, includeUnstable)
			.then((result) => {
				if (cancelled) return;
				setRows(result);
				const preselect = pendingPreselectRef.current;
				pendingPreselectRef.current = null;
				const match = preselect && result.find((row) => row.id === preselect.id);
				if (match) callbacksRef.current.onSelectRow(match);
			})
			.catch((error) => {
				if (cancelled) return;
				callbacksRef.current.onLoadError(getErrorMessage(error, 'Failed to fetch jar versions.'));
				setRows([]);
			})
			.finally(() => {
				if (cancelled) return;
				setIsLoading(false);
				callbacksRef.current.onLoadingChange?.(false);
			});

		return () => {
			cancelled = true;
		};
	}, [activeTab, includeUnstable]);

	const selectTab = (tab: JarTab) => {
		setActiveTab(tab);
		setIncludeUnstable(false);
	};

	const visibleRows = React.useMemo(
		() => (provider ? rows.filter((row) => row.providerId === provider) : rows),
		[provider, rows],
	);

	return (
		<>
			{!lockedTab && (
				<SegmentedControl
					fullWidth
					aria-label='Server type'
					className='mb-3'
					value={activeTab}
					onValueChange={selectTab}
					options={tabOptions}
					disabled={disabled}
				/>
			)}

			<JarVersionSelectorPane
				tab={activeTab}
				provider={provider}
				revealStability={preselectRow?.stability}
				rows={visibleRows}
				isLoading={isLoading}
				installedMajors={installedMajors}
				isCheckingJavaCompatibility={isCheckingJavaCompatibility}
				selectedRowId={selectedRowId}
				onSelectRow={onSelectRow}
				onRequestUnstableVersions={() => setIncludeUnstable(true)}
			/>
		</>
	);
};

export default JarBrowser;
