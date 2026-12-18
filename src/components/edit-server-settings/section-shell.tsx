import React from 'react';
import { SettingsRows } from '../settings/settings-row';
import { cn } from '@/lib/utils';
import { useEditServerSettings } from './context';

export const SectionShell: React.FC<{ children: React.ReactNode }> = ({ children }) => {
	const { isFormLocked } = useEditServerSettings();
	return (
		<SettingsRows
			aria-disabled={isFormLocked}
			className={cn('transition-opacity', isFormLocked && 'pointer-events-none opacity-50')}>
			{children}
		</SettingsRows>
	);
};

export const SettingsErrorNote: React.FC = () => {
	const { settingsError } = useEditServerSettings();
	if (!settingsError) return null;
	return <p className='text-sm text-destructive'>{settingsError}</p>;
};
