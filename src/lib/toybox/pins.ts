/**
 * Which Toybox actions are pinned to the Overview. Stored per server in
 * `.mserve-toybox.json` (`pins`); a server whose pins were never changed has
 * none stored and uses {@link DEFAULT_TOYBOX_PINS}. A custom button's pin is
 * `custom:<button id>` (`./custom-buttons.ts`).
 */
import { TOYBOX_ACTIONS, type ToyboxAction } from './actions';

/** Today's Overview panels plus Ban IP. */
export const DEFAULT_TOYBOX_PINS: readonly string[] = TOYBOX_ACTIONS.filter((action) => action.defaultPinned).map(
	(action) => action.id,
);

/** The pins a server uses: the stored ones, or the defaults when none are stored. */
export const resolveToyboxPins = (stored: readonly string[] | null | undefined): readonly string[] =>
	stored ?? DEFAULT_TOYBOX_PINS;

/**
 * `pins` with `id` pinned or unpinned. Ids this build doesn't know (a newer
 * mserve's action) are kept, so going back a version doesn't lose them.
 */
export const setToyboxPin = (pins: readonly string[], id: string, pinned: boolean): readonly string[] => {
	if (pinned) return pins.includes(id) ? pins : [...pins, id];
	return pins.includes(id) ? pins.filter((pin) => pin !== id) : pins;
};

/**
 * The pinned actions for one Overview panel: the registry's in registry
 * order, then the custom buttons' (`custom`, from `buildCustomButtonAction`)
 * in the order they are listed.
 */
export const getPinnedToyboxActions = (
	pins: readonly string[],
	{ needsPlayer }: { needsPlayer: boolean },
	custom: readonly ToyboxAction[] = [],
): ToyboxAction[] => {
	const pinned = new Set(pins);
	return [...TOYBOX_ACTIONS, ...custom].filter(
		(action) => action.pinnable && action.needsPlayer === needsPlayer && pinned.has(action.id),
	);
};
