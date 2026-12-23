type BownMarkProps = {
  className?: string;
};

export function BownMark({ className }: BownMarkProps) {
  return (
    <svg
      aria-hidden="true"
      className={className}
      fill="none"
      viewBox="0 0 36 36"
    >
      <path
        d="M4 4h3v28H4zM10 4h1v28h-1zM14 4h4v28h-4zM22 4h1v28h-1zM26 4h3v28h-3z"
        fill="currentColor"
      />
      <path
        className="transition-colors duration-200 ease-out group-hover/brand:stroke-primary group-focus-visible/brand:stroke-primary"
        d="M1 18C7 9 12 9 18 18s11 9 17 0M1 18c6 9 11 9 17 0s11-9 17 0"
        stroke="currentColor"
        strokeWidth="1.2"
      />
    </svg>
  );
}
