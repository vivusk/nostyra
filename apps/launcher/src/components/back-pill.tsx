/** "‹ Library": back to the page before. */
export function BackPill({ label, onClick, className = "" }: { label: string; onClick: () => void; className?: string }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`inline-flex h-11 cursor-pointer items-center gap-2 self-start rounded-[22px] border-0 bg-[rgba(10,10,16,0.6)] px-4 font-body font-semibold text-text phone:text-xs ${className}`}
    >
      <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" aria-hidden="true">
        <path d="M15 18l-6-6 6-6" />
      </svg>
      {label}
    </button>
  );
}
