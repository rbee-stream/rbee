import { type SVGProps, useId } from 'react'

export interface BeeMarkProps extends SVGProps<SVGSVGElement> {
  size?: number | string
}

/**
 * The rbee stream mark: a honeycomb cell with a bee's wings, striped by two streams.
 *
 * The cell is amber. The wings follow `currentColor`, so they turn light on dark surfaces and dark on light
 * ones with the surrounding text colour. Below 25px the stripes and the gap around the cell get heavier so
 * the streams stay visible in a favicon-sized mark.
 *
 * The same drawing is in apps/marketplace/scripts/generate-og.mjs (favicon, app icons, share images).
 */

const HEX =
  'M44.8 25Q50 22 55.2 25L77.71 38Q82.91 41 82.91 47L82.91 73Q82.91 79 77.71 82L55.2 95Q50 98 44.8 95L22.29 82Q17.09 79 17.09 73L17.09 47Q17.09 41 22.29 38Z'

const FULL = {
  wings:
    'M50 38.5C38.87 44.12 26.56 43.36 16.99 40.43C6.95 37.36 0.34 29.93 2.18 23.88C4.03 17.83 13.68 15.37 23.72 18.44C33.28 21.36 43.91 27.62 50 38.5ZM50 38.5C56.09 27.62 66.72 21.36 76.28 18.44C86.32 15.37 95.97 17.83 97.82 23.88C99.66 29.93 93.05 37.36 83.01 40.43C73.44 43.36 61.13 44.12 50 38.5Z',
  streams:
    'M17.09 48.5C19.83 49.65 22.58 50.8 25.32 51.61C28.06 52.43 30.8 52.9 33.55 52.9C36.29 52.9 39.03 52.43 41.77 51.61C44.52 50.8 47.26 49.65 50 48.5C52.74 47.35 55.48 46.2 58.23 45.39C60.97 44.57 63.71 44.1 66.45 44.1C69.2 44.1 71.94 44.57 74.68 45.39C77.42 46.2 80.17 47.35 82.91 48.5M17.09 71.5C19.83 72.65 22.58 73.8 25.32 74.61C28.06 75.43 30.8 75.9 33.55 75.9C36.29 75.9 39.03 75.43 41.77 74.61C44.52 73.8 47.26 72.65 50 71.5C52.74 70.35 55.48 69.2 58.23 68.39C60.97 67.57 63.71 67.1 66.45 67.1C69.2 67.1 71.94 67.57 74.68 68.39C77.42 69.2 80.17 70.35 82.91 71.5',
  streamWidth: 7,
  gap: 3,
}

const SMALL = {
  wings:
    'M50 38.5C38.65 44.83 26.26 44.31 16.7 41.39C6.66 38.32 0.17 30.46 2.18 23.88C4.19 17.31 13.97 14.41 24.01 17.48C33.57 20.41 44.13 26.9 50 38.5ZM50 38.5C55.87 26.9 66.43 20.41 75.99 17.48C86.03 14.41 95.81 17.31 97.82 23.88C99.83 30.46 93.34 38.32 83.3 41.39C73.74 44.31 61.35 44.83 50 38.5Z',
  streams:
    'M17.09 48.5C19.83 49.44 22.58 50.38 25.32 51.05C28.06 51.71 30.8 52.1 33.55 52.1C36.29 52.1 39.03 51.71 41.77 51.05C44.52 50.38 47.26 49.44 50 48.5C52.74 47.56 55.48 46.62 58.23 45.95C60.97 45.29 63.71 44.9 66.45 44.9C69.2 44.9 71.94 45.29 74.68 45.95C77.42 46.62 80.17 47.56 82.91 48.5M17.09 71.5C19.83 72.44 22.58 73.38 25.32 74.05C28.06 74.71 30.8 75.1 33.55 75.1C36.29 75.1 39.03 74.71 41.77 74.05C44.52 73.38 47.26 72.44 50 71.5C52.74 70.56 55.48 69.62 58.23 68.95C60.97 68.29 63.71 67.9 66.45 67.9C69.2 67.9 71.94 68.29 74.68 68.95C77.42 69.62 80.17 70.56 82.91 71.5',
  streamWidth: 9.5,
  gap: 4,
}

export function BeeMark({ size = 24, className, ...props }: BeeMarkProps) {
  // useId returns ":r1:", which is not safe inside url(#...) in every browser.
  const id = useId().replace(/:/g, '')
  const small = typeof size === 'number' && size < 25
  const d = small ? SMALL : FULL

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 6.5 100 100"
      className={className}
      {...props}
    >
      <defs>
        {/* Cutting the two streams out of the cell. Square caps run the strokes past the cell edge. */}
        <mask id={`${id}-cell`}>
          <path d={HEX} fill="#fff" />
          <path d={d.streams} stroke="#000" strokeWidth={d.streamWidth} strokeLinecap="square" fill="none" />
        </mask>
        {/* Keeping a gap between the wings and the cell. */}
        <mask id={`${id}-wings`}>
          <rect y="0" width="100" height="110" fill="#fff" />
          <path d={HEX} fill="#000" stroke="#000" strokeWidth={d.gap * 2} strokeLinejoin="round" />
        </mask>
        <linearGradient id={`${id}-amber`} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#fbbf24" />
          <stop offset="1" stopColor="#d97706" />
        </linearGradient>
      </defs>
      <path d={d.wings} fill="currentColor" mask={`url(#${id}-wings)`} />
      <path d={HEX} fill={`url(#${id}-amber)`} mask={`url(#${id}-cell)`} />
    </svg>
  )
}
