import React from 'react';
import { toast } from 'sonner';
import { useAutoSave } from '@/hooks/use-auto-save';
import { getErrorMessage } from '@/lib/utils';

type Args<T> = {
	/** The stored value the editor starts from. */
	initial: T;
	/** Writes the draft. Throw to fail it. */
	save: (value: T) => Promise<void>;
	/** What is saved, for the toasts ("the announcements"). */
	what: string;
};

/**
 * An auto-saving draft for a Toybox editor (`hooks/use-auto-save.ts`): each
 * change saves at once, or after a pause while typing (`flush` on blur saves
 * right away). The draft is never replaced by the save's answer, so what is
 * typed while a save runs stays.
 */
export const useToyboxDraft = <T>({ initial, save, what }: Args<T>) => {
	const [draft, setDraft] = React.useState<T>(initial);
	const [saved, setSaved] = React.useState<T>(initial);
	const isDirty = React.useMemo(() => JSON.stringify(draft) !== JSON.stringify(saved), [draft, saved]);

	const { status, flush, retry } = useAutoSave({
		changeKey: draft,
		isDirty,
		save: async () => {
			const sent = draft;
			try {
				await save(sent);
				setSaved(sent);
			} catch (err) {
				toast.error(getErrorMessage(err, `Could not save ${what}.`));
				throw err;
			}
		},
		onAbandoned: (err) =>
			toast.error(`${what[0].toUpperCase()}${what.slice(1)} were not saved. ${getErrorMessage(err, 'The change could not be saved.')}`),
	});

	return { draft, setDraft, status, flush, retry };
};
