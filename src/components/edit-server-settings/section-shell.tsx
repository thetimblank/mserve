import React from 'react';
import { AutoSaveIndicator } from '../auto-save/auto-save-indicator';
import { SettingsRows } from '../settings/settings-row';
import { cn } from '@/lib/utils';
import { useEditServerSettings } from './context';

/** `needsStopped` also locks the rows unless the server is offline (moving it). */
export const SectionShell: React.FC<{ children: React.ReactNode; needsStopped?: boolean }> = ({
	children,
	needsStopped = false,
}) => {
	const { isFormLocked, isOffline, saveStatus, retrySave } = useEditServerSettings();
	const isLocked = isFormLocked || (needsStopped && !isOffline);
	return (
		<>
			<AutoSaveIndicator status={saveStatus} onRetry={retrySave} />
			<SettingsRows
				aria-disabled={isLocked}
				className={cn('transition-opacity', isLocked && 'pointer-events-none opacity-50')}>
				{children}
			</SettingsRows>
		</>
	);
};

export const SettingsErrorNote: React.FC = () => {
	const { settingsError } = useEditServerSettings();
	if (!settingsError) return null;
	return <p className='text-sm text-destructive'>{settingsError}</p>;
};
