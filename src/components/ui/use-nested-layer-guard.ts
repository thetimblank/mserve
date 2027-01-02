import * as React from 'react';

/**
 * For `Dialog`, `Sheet` and `Drawer` content: keeps it open when a press lands while a modal
 * menu or select (a higher Radix layer) is open. That layer sets `pointer-events: none`
 * on the content, so the press hits the body and Radix would read it as a click outside
 * once it completes. Clicking away from an open dropdown should only close the dropdown.
 * Relies on Radix's inline `pointer-events` style on the layer; the tests catch a change.
 * (`AlertDialog` never closes on an outside press, so it doesn't need this.)
 *
 * Spread the result onto the Radix `Content`.
 */
export function useNestedLayerGuard<E extends { preventDefault: () => void }>(
	forwardedRef: React.Ref<HTMLDivElement> | undefined,
	onPointerDownOutside: ((event: E) => void) | undefined,
) {
	const contentRef = React.useRef<HTMLDivElement | null>(null);
	const pressedWhileNestedOpen = React.useRef(false);

	React.useEffect(() => {
		// Capture phase, so it runs before Radix's handlers and the dropdown's own dismissal.
		const record = () => {
			pressedWhileNestedOpen.current = contentRef.current?.style.pointerEvents === 'none';
		};
		document.addEventListener('pointerdown', record, true);
		return () => document.removeEventListener('pointerdown', record, true);
	}, []);

	const ref = React.useCallback(
		(node: HTMLDivElement | null) => {
			contentRef.current = node;
			if (typeof forwardedRef === 'function') forwardedRef(node);
			else if (forwardedRef) (forwardedRef as React.MutableRefObject<HTMLDivElement | null>).current = node;
		},
		[forwardedRef],
	);

	return {
		ref,
		onPointerDownOutside: (event: E) => {
			onPointerDownOutside?.(event);
			if (pressedWhileNestedOpen.current) event.preventDefault();
		},
	};
}
