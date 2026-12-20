/**
 * The online-player picker of the Toybox: the Players section's target and the
 * second player of a teleport. Both follow one rule: the first player who is
 * online is picked for you, and a picked player who leaves stays picked (with
 * a note), so an action never lands on someone else.
 */
import React from 'react';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import type { OnlinePlayer } from '@/lib/player-actions';
import { cn } from '@/lib/utils';

/** Picks the first online player other than `avoid` while nothing is picked yet. */
export const useDefaultPickedPlayer = (
	players: readonly OnlinePlayer[],
	picked: string | null,
	setPicked: (name: string) => void,
	avoid?: string | null,
) => {
	React.useEffect(() => {
		if (picked !== null) return;
		const first = players.find((entry) => entry.name.toLowerCase() !== avoid?.toLowerCase());
		if (first) setPicked(first.name);
	}, [players, picked, setPicked, avoid]);
};

type Props = {
	players: readonly OnlinePlayer[];
	/** The picked name; it can be someone who left. */
	value: string | null;
	onChange: (name: string) => void;
	label: string;
	/** The id of the select, for a visible label to point at. */
	id?: string;
	/** A player who can't be picked (the one being teleported). */
	avoid?: string | null;
	disabled?: boolean;
	className?: string;
};

export const ToyboxPlayerPicker: React.FC<Props> = ({
	players,
	value,
	onChange,
	label,
	id,
	avoid,
	disabled,
	className,
}) => {
	const present = value !== null && players.some((entry) => entry.name === value);
	const left = value !== null && !present;
	const isSame = (name: string) => name.toLowerCase() === avoid?.toLowerCase();
	const isAvoided = value !== null && isSame(value);
	const others = avoid ? players.filter((entry) => !isSame(entry.name)) : players;

	return (
		<div className={cn('flex flex-col gap-2', className)}>
			<Select value={present ? value : ''} onValueChange={onChange} disabled={disabled}>
				<SelectTrigger id={id} aria-label={label} className='w-full max-w-xs'>
					<SelectValue placeholder={others.length === 0 ? 'No other player is online' : 'Pick a player'} />
				</SelectTrigger>
				<SelectContent>
					{players.map((entry) => (
						<SelectItem key={entry.name} value={entry.name}>
							{entry.name}
						</SelectItem>
					))}
				</SelectContent>
			</Select>
			{left && <p className='text-sm text-muted-foreground'>{value} left the server. Pick another player.</p>}
			{isAvoided && <p className='text-sm text-muted-foreground'>Pick a player other than {avoid}.</p>}
		</div>
	);
};
