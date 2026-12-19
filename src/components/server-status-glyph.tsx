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
 * - starting: the ring opens into an arc that spins up and breathes longer
 * - online: the arc closes, then a dot springs in with one glow pulse, then a
 *   slow breathing halo (the dot turns into a tinted disc when TPS is shown)
 * - stopping: the dot hollows out into a short arc that kicks, then winds down
 * - crashed: the ring snaps open, shakes once and settles broken, with a "!"
 * - sleeping: a dim ring around a crescent (the dot with a bite taken out)
 *
 * Every property lives in a motion value that is animated from wherever it is
 * now, so any interrupt (online arriving mid-spin, a crash mid-stop) continues
 * from the current pose. Motion values write straight to the DOM, so nothing
 * here re-renders per frame, and only transforms, opacity and SVG attributes
 * animate (no layout).
 */

const EASE_OUT = [0.22, 1, 0.36, 1] as const;
const RING_RADIUS = 40;
const DOT_RADIUS = 33;
const MOON_RADIUS = 30;
/** Where the crescent's bite sits (up and to the right of the centre). */
const BITE_X = 59;
const BITE_Y = 41;
const BITE_RADIUS = 28;
const STARTING_SPIN = 520;
const STOPPING_SPIN = 130;
/** Angle the broken ring settles at, so its gap sits at the upper right. */
const CRASH_ANGLE = 76;
const DOT_OPACITY_SOLID = 0.95;
const DOT_OPACITY_TINTED = 0.22;

interface Pose {
	arc: number;
	ring: number;
	dot: number;
	dotOpacity: number;
	bite: number;
	bang: number;
	breathe: number;
	angle: number;
}

/** The resting pose of each status. Reduced motion jumps straight to these. */
const poseFor = (status: ServerStatus, tpsShown: boolean): Pose => {
	const base: Pose = {
		arc: 1,
		ring: 1,
		dot: 0,
		dotOpacity: 1,
		bite: 0,
		bang: 0,
		breathe: 0,
		angle: 0,
	};
	switch (status) {
		case 'offline':
			return { ...base, ring: 0.85 };
		case 'starting':
			return { ...base, arc: 0.3 };
		case 'online':
			return {
				...base,
				dot: DOT_RADIUS,
				dotOpacity: tpsShown ? DOT_OPACITY_TINTED : DOT_OPACITY_SOLID,
				breathe: 1,
			};
		case 'closing':
			return { ...base, arc: 0.3, angle: 180 };
		case 'crashed':
			return { ...base, arc: 0.8, bang: 1, angle: CRASH_ANGLE };
		case 'sleeping':
			return {
				...base,
				ring: 0.5,
				dot: MOON_RADIUS,
				dotOpacity: 0.9,
				bite: BITE_RADIUS,
				breathe: 1,
			};
	}
};

interface Props {
	status: ServerStatus;
	/** TPS is drawn over the glyph, so the online dot turns into a tinted disc. */
	tpsShown: boolean;
	reduceMotion: boolean;
	className?: string;
}

const ServerStatusGlyph: React.FC<Props> = ({ status, tpsShown, reduceMotion, className }) => {
	const ids = React.useId().replace(/:/g, '');
	const initial = React.useRef(poseFor(status, tpsShown));
	const arc = useMotionValue(initial.current.arc);
	const ring = useMotionValue(initial.current.ring);
	const dot = useMotionValue(initial.current.dot);
	const dotOpacity = useMotionValue(initial.current.dotOpacity);
	const bite = useMotionValue(initial.current.bite);
	const bang = useMotionValue(initial.current.bang);
	const halo = useMotionValue(0);
	const breathe = useMotionValue(initial.current.breathe);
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

	// Latest TPS flag for effects that must not restart when it flips.
	const tpsShownRef = React.useRef(tpsShown);
	tpsShownRef.current = tpsShown;
	const hasEnteredRef = React.useRef(false);

	React.useEffect(() => {
		const wasEntered = hasEnteredRef.current;
		hasEnteredRef.current = true;
		const pose = poseFor(status, tpsShownRef.current);

		if (reduceMotion) {
			// No spin, shake or pulse: jump to the readable resting shape.
			speed.set(0);
			arc.set(pose.arc);
			ring.set(pose.ring);
			dot.set(pose.dot);
			dotOpacity.set(pose.dotOpacity);
			bite.set(pose.bite);
			bang.set(pose.bang);
			angle.set(pose.angle);
			halo.set(0);
			breathe.set(0);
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
				to(dot, 0, 0.3);
				to(dotOpacity, 1);
				to(bite, 0);
				to(bang, 0);
				to(halo, 0, 0.3);
				to(breathe, 0, 0.3);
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
				to(dot, 0, 0.3, { ease: 'easeIn' });
				to(dotOpacity, 1);
				to(bite, 0);
				to(bang, 0);
				to(halo, 0, 0.3);
				to(breathe, 0, 0.2);
				break;
			case 'online': {
				// The arc closes while it is still coasting to a stop.
				settleSpin(0.6);
				to(arc, 1, 0.55);
				to(ring, 1);
				to(bite, 0);
				to(bang, 0);
				go(dot, DOT_RADIUS, {
					type: 'spring',
					stiffness: 240,
					damping: 15,
					delay: 0.3,
				});
				go(dotOpacity, pose.dotOpacity, { duration: 0.4, delay: 0.3 });
				if (wasEntered)
					go(halo, [null, 0.9, 0], {
						duration: 1.1,
						delay: 0.4,
						times: [0, 0.25, 1],
					});
				else halo.set(0);
				to(breathe, 1, 0.6, { delay: wasEntered ? 1.3 : 0 });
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
				go(dot, 0, { duration: 0.4, ease: 'easeIn' });
				to(dotOpacity, 1);
				to(bite, 0);
				to(bang, 0);
				to(halo, 0, 0.3);
				to(breathe, 0, 0.2);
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
				to(dot, 0, 0.25);
				to(dotOpacity, 1);
				to(bite, 0);
				to(halo, 0, 0.2);
				to(breathe, 0, 0.2);
				break;
			}
			case 'sleeping':
				settleSpin(0.5);
				to(arc, 1, 0.5);
				to(ring, pose.ring, 0.6);
				go(dot, MOON_RADIUS, {
					type: 'spring',
					stiffness: 180,
					damping: 18,
					delay: 0.1,
				});
				to(dotOpacity, pose.dotOpacity);
				to(bite, BITE_RADIUS, 0.7, { delay: 0.25 });
				to(bang, 0);
				to(halo, 0, 0.3);
				to(breathe, 1, 0.8, { delay: 0.6 });
				break;
		}

		return () => {
			live = false;
			controls.forEach((control) => control.stop());
		};
	}, [angle, arc, bang, bite, breathe, dot, dotOpacity, halo, reduceMotion, ring, shake, speed, status]);

	// TPS arriving or leaving only retints the online disc; it must not replay the pulse.
	React.useEffect(() => {
		if (status !== 'online') return;
		const target = tpsShown ? DOT_OPACITY_TINTED : DOT_OPACITY_SOLID;
		if (reduceMotion) {
			dotOpacity.set(target);
			return;
		}
		const control = animate(dotOpacity, target, {
			duration: 0.45,
			ease: 'easeInOut',
		});
		return () => control.stop();
	}, [dotOpacity, reduceMotion, status, tpsShown]);

	const haloId = `${ids}-halo`;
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
				<radialGradient id={haloId}>
					<stop offset='45%' stopColor='currentColor' stopOpacity='0.55' />
					<stop offset='100%' stopColor='currentColor' stopOpacity='0' />
				</radialGradient>
				<mask id={maskId} maskUnits='userSpaceOnUse' x='0' y='0' width='100' height='100'>
					<rect x='0' y='0' width='100' height='100' fill='white' />
					<m.circle cx={BITE_X} cy={BITE_Y} r={bite} fill='black' />
				</mask>
			</defs>
			<m.g style={{ x: shake }}>
				{/* One-off glow pulse when the dot locks in. */}
				<m.circle cx='50' cy='50' r='49' fill={`url(#${haloId})`} style={{ opacity: halo }} />
				{/* Slow breathing halo, driven by CSS so it costs no JS frames. */}
				<m.g style={{ opacity: breathe }}>
					<circle className='status-breathe' cx='50' cy='50' r='49' fill={`url(#${haloId})`} />
				</m.g>
				<m.circle
					cx='50'
					cy='50'
					r={RING_RADIUS}
					stroke='currentColor'
					strokeWidth='6'
					strokeLinecap='round'
					style={{ pathLength: arc, rotate: ringRotate, opacity: ring }}
				/>
				<m.circle
					cx='50'
					cy='50'
					r={dot}
					fill='currentColor'
					mask={`url(#${maskId})`}
					style={{ opacity: dotOpacity }}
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
