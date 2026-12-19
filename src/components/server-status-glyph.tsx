import React from 'react';
import {
	animate,
	cancelFrame,
	frame,
	m,
	useMotionValue,
	useTransform,
	type AnimationPlaybackControls,
} from 'motion/react';
import type { ServerStatus } from '@/data/server-status';
import { cn } from '@/lib/utils';

/**
 * One SVG that every lifecycle status morphs through, so nothing is ever swapped
 * out:
 *
 * - offline: a closed, muted ring
 * - starting: the ring opens into an arc that spins up while its length grows and shrinks
 * - online: the arc closes while the spin coasts to a stop
 * - stopping: the ring opens into a short arc that kicks, then winds down
 * - crashed: the ring snaps open, shakes once and settles broken, with a "!"
 * - sleeping: a dim ring around a crescent (a disc with a bite taken out)
 *
 * Every property lives in a motion value that is animated from wherever it is
 * now, so any interrupt (online arriving mid-spin, a crash mid-stop) continues
 * from the current pose. Motion values write straight to the DOM, so nothing
 * here re-renders per frame, and only transforms, opacity and SVG attributes
 * animate (no layout).
 */

const EASE_OUT = [0.22, 1, 0.36, 1] as const;
const RING_RADIUS = 40;
const MOON_RADIUS = 30;
/** Where the crescent's bite sits (up and to the right of the centre). */
const BITE_X = 59;
const BITE_Y = 41;
const BITE_RADIUS = 28;
const STARTING_SPIN = 520;
const STOPPING_SPIN = 130;
/** Angle the broken ring settles at, so its gap sits at the upper right. */
const CRASH_ANGLE = 76;

interface Pose {
	arc: number;
	ring: number;
	moon: number;
	bite: number;
	bang: number;
	angle: number;
}

/** The resting pose of each status. Reduced motion jumps straight to these. */
const poseFor = (status: ServerStatus): Pose => {
	const base: Pose = {
		arc: 1,
		ring: 1,
		moon: 0,
		bite: 0,
		bang: 0,
		angle: 0,
	};
	switch (status) {
		case 'offline':
			return { ...base, ring: 0.85 };
		case 'starting':
			return { ...base, arc: 0.3 };
		case 'online':
			return base;
		case 'closing':
			return { ...base, arc: 0.3, angle: 180 };
		case 'crashed':
			return { ...base, arc: 0.8, bang: 1, angle: CRASH_ANGLE };
		case 'sleeping':
			return { ...base, ring: 0.5, moon: MOON_RADIUS, bite: BITE_RADIUS };
	}
};

interface Props {
	status: ServerStatus;
	reduceMotion: boolean;
	className?: string;
}

const ServerStatusGlyph: React.FC<Props> = ({ status, reduceMotion, className }) => {
	const ids = React.useId().replace(/:/g, '');
	const initial = React.useRef(poseFor(status));
	const arc = useMotionValue(initial.current.arc);
	const ring = useMotionValue(initial.current.ring);
	const moon = useMotionValue(initial.current.moon);
	const bite = useMotionValue(initial.current.bite);
	const bang = useMotionValue(initial.current.bang);
	const shake = useMotionValue(0);
	const angle = useMotionValue(initial.current.angle);
	/** Degrees per second; the frame loop below integrates it into `angle`. */
	const speed = useMotionValue(0);
	const ringRotate = useTransform(angle, (value) => value - 90);

	// Integrate speed into angle. The loop only runs while the glyph is spinning,
	// so an idle glyph costs no frames.
	React.useEffect(() => {
		let running = false;
		const tick = ({ delta }: { delta: number }) => {
			const current = speed.get();
			if (current <= 0.5) {
				running = false;
				cancelFrame(tick);
				return;
			}
			angle.set(angle.get() + (current * delta) / 1000);
		};
		const unsubscribe = speed.on('change', (value) => {
			if (value > 0.5 && !running) {
				running = true;
				frame.update(tick, true);
			}
		});
		return () => {
			unsubscribe();
			cancelFrame(tick);
		};
	}, [angle, speed]);

	React.useEffect(() => {
		const pose = poseFor(status);

		if (reduceMotion) {
			// No spin or shake: jump to the readable resting shape.
			speed.set(0);
			arc.set(pose.arc);
			ring.set(pose.ring);
			moon.set(pose.moon);
			bite.set(pose.bite);
			bang.set(pose.bang);
			angle.set(pose.angle);
			shake.set(0);
			return;
		}

		let live = true;
		const controls: AnimationPlaybackControls[] = [];
		const go = (...args: Parameters<typeof animate>) => {
			const control = animate(...args);
			controls.push(control);
			return control;
		};
		const to = (value: typeof arc, target: number, duration = 0.4, extra: object = {}) =>
			go(value, target, { duration, ease: EASE_OUT, ...extra });

		// Shared by every state that is not a spinner or a crash.
		const settleSpin = (duration = 0.5) => go(speed, 0, { duration, ease: 'easeOut' });

		switch (status) {
			case 'offline':
				settleSpin(0.45);
				to(arc, 1, 0.5);
				to(ring, pose.ring);
				to(bang, 0);
				to(moon, 0, 0.3);
				to(bite, 0, 0.3);
				break;
			case 'starting':
				go(speed, STARTING_SPIN, { duration: 1.3, ease: 'easeIn' });
				to(arc, 0.3, 0.6).then(() => {
					// The arc grows and shrinks while it spins.
					if (live)
						go(arc, [0.3, 0.62, 0.3], {
							duration: 1.8,
							ease: 'easeInOut',
							repeat: Infinity,
						});
				});
				to(ring, 1);
				to(bang, 0);
				to(moon, 0, 0.3);
				to(bite, 0, 0.3);
				break;
			case 'online': {
				// The arc closes while it is still coasting to a stop.
				settleSpin(0.6);
				to(arc, 1, 0.55);
				to(ring, 1);
				to(bang, 0);
				to(moon, 0, 0.3);
				to(bite, 0, 0.3);
				break;
			}
			case 'closing':
				go(speed, [null, STARTING_SPIN * 0.9, STOPPING_SPIN], {
					duration: 2.6,
					times: [0, 0.1, 1],
					ease: 'easeOut',
				});
				to(arc, 0.5, 0.35).then(() => {
					// The arc winds down as the spin slows.
					if (live) go(arc, 0.2, { duration: 2.4, ease: 'easeOut' });
				});
				to(ring, 1);
				to(bang, 0);
				to(moon, 0, 0.3);
				to(bite, 0, 0.3);
				break;
			case 'crashed': {
				const carried = speed.get();
				speed.set(0);
				const target = Math.round((angle.get() - CRASH_ANGLE) / 360) * 360 + CRASH_ANGLE;
				go(angle, target, {
					type: 'spring',
					stiffness: 320,
					damping: 13,
					velocity: carried,
				});
				to(arc, 0.8, 0.18);
				to(ring, 1);
				to(bang, 1, 0.25, { delay: 0.12 });
				go(shake, [0, -3, 3, -2, 2, -1, 0], { duration: 0.5 });
				to(moon, 0, 0.2);
				to(bite, 0, 0.2);
				break;
			}
			case 'sleeping':
				settleSpin(0.5);
				to(arc, 1, 0.5);
				to(ring, pose.ring, 0.6);
				to(bang, 0);
				go(moon, MOON_RADIUS, {
					type: 'spring',
					stiffness: 180,
					damping: 18,
					delay: 0.1,
				});
				to(bite, BITE_RADIUS, 0.7, { delay: 0.25 });
				break;
		}

		return () => {
			live = false;
			controls.forEach((control) => control.stop());
		};
	}, [angle, arc, bang, bite, moon, reduceMotion, ring, shake, speed, status]);

	const maskId = `${ids}-bite`;

	return (
		<svg
			data-slot='server-status-svg'
			viewBox='0 0 100 100'
			fill='none'
			aria-hidden='true'
			focusable='false'
			className={cn('block overflow-visible', className)}>
			<defs>
				<mask id={maskId} maskUnits='userSpaceOnUse' x='0' y='0' width='100' height='100'>
					<rect x='0' y='0' width='100' height='100' fill='white' />
					<m.circle cx={BITE_X} cy={BITE_Y} r={bite} fill='black' />
				</mask>
			</defs>
			<m.g style={{ x: shake }}>
				<m.circle
					cx='50'
					cy='50'
					r={RING_RADIUS}
					stroke='currentColor'
					strokeWidth='6'
					strokeLinecap='round'
					style={{ pathLength: arc, rotate: ringRotate, opacity: ring }}
				/>
				{/* Sleeping crescent; radius 0 in every other state. */}
				<m.circle
					data-slot='server-status-moon'
					cx='50'
					cy='50'
					r={moon}
					fill='currentColor'
					fillOpacity='0.9'
					mask={`url(#${maskId})`}
				/>
				<m.g style={{ opacity: bang }} stroke='currentColor' strokeWidth='6' strokeLinecap='round'>
					<path d='M50 33 V53' />
					<path d='M50 65 V65.1' />
				</m.g>
			</m.g>
		</svg>
	);
};

export default ServerStatusGlyph;
