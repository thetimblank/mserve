import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';

import { UserProvider, useUser } from '@/data/user';
import { LAST_SEEN_VERSION_KEY, WhatsNewDialog } from './whats-new-dialog';

const app = vi.hoisted(() => ({ version: '3.8.0' }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: () => Promise.resolve(app.version) }));
// The setup file's mock of `core` has no `isTauri`.
vi.mock('@tauri-apps/api/core', () => ({ isTauri: () => true, invoke: vi.fn() }));

const USER_STORAGE_KEY = 'mserve.user.v1';
const TITLE = "What's new in MSERVE 3.8.0";

/** What 3.7.0 left behind for someone who had been through the welcome tour. */
const storeExistingUser = () => localStorage.setItem(USER_STORAGE_KEY, JSON.stringify({ onboarding_completed: true }));
const lastSeen = () => JSON.parse(localStorage.getItem(LAST_SEEN_VERSION_KEY) ?? 'null');

/** Stands in for finishing the welcome tour. */
const FinishTour = () => {
	const { updateUser } = useUser();
	return <button onClick={() => updateUser({ onboarding_completed: true })}>finish tour</button>;
};

const launch = async () => {
	const view = render(
		<React.StrictMode>
			<UserProvider>
				<WhatsNewDialog />
				<FinishTour />
			</UserProvider>
		</React.StrictMode>,
	);
	await act(async () => {});
	return view;
};

beforeEach(() => {
	localStorage.clear();
	app.version = '3.8.0';
});

describe('WhatsNewDialog', () => {
	it('shows once to someone upgrading from 3.7.0', async () => {
		storeExistingUser();
		const first = await launch();
		expect(screen.getByRole('dialog', { name: TITLE })).toHaveTextContent('Toybox tab');
		expect(lastSeen()).toBe('3.8.0');
		first.unmount();

		await launch();
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
	});

	it('closes on Got it', async () => {
		storeExistingUser();
		await launch();
		fireEvent.click(screen.getByRole('button', { name: 'Got it' }));
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
	});

	it('stays away on a fresh install, during the tour and after it', async () => {
		const first = await launch();
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
		fireEvent.click(screen.getByRole('button', { name: 'finish tour' }));
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
		first.unmount();

		await launch();
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
	});

	it('shows after a later update', async () => {
		storeExistingUser();
		localStorage.setItem(LAST_SEEN_VERSION_KEY, JSON.stringify('3.7.0'));
		await launch();
		expect(screen.getByRole('dialog', { name: TITLE })).toBeInTheDocument();
	});

	it('does not show again from a pre-release to its release, or after a downgrade', async () => {
		storeExistingUser();
		localStorage.setItem(LAST_SEEN_VERSION_KEY, JSON.stringify('3.8.0-1'));
		const first = await launch();
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
		first.unmount();

		app.version = '3.7.0';
		await launch();
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
		expect(lastSeen()).toBe('3.8.0-1');
	});

	it('says nothing for a version the changelog does not have', async () => {
		storeExistingUser();
		app.version = '3.7.0';
		await launch();
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
	});
});
