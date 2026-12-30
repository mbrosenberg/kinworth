/** The Kinworth mark: a person whose raised arm turns the figure into a K. Same drawing as public/icon.svg. */
export function Logo({ className = "size-7" }: { className?: string }) {
  return (
    <svg viewBox="0 0 64 64" aria-hidden="true" className={`shrink-0 ${className}`}>
      <rect width="64" height="64" rx="15" fill="#047857" />
      <g fill="none" strokeLinecap="round" strokeWidth="8">
        <path d="M31 36 44 50" stroke="#fff" />
        <path d="M20 42 42 21" stroke="#6ee7b7" />
        <path d="M20 28v22" stroke="#fff" />
      </g>
      <circle cx="20" cy="15.5" r="5.5" fill="#fff" />
      <circle cx="46" cy="16.5" r="6.5" fill="#fbbf24" />
    </svg>
  );
}
