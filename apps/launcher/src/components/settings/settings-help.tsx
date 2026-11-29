// Short Settings help line with optional in-place "Learn more" details.
import { useId, useState, type ReactNode } from "react";

interface Props {
  children: ReactNode;
  /** Details shown below after "Learn more". */
  more?: ReactNode;
}

export function SettingsHelp({ children, more }: Props) {
  const [open, setOpen] = useState(false);
  const moreId = useId();
  return (
    <>
      <p className="m-0 text-xs text-muted">
        {children}
        {more && (
          <>
            {" "}
            <button
              type="button"
              aria-expanded={open}
              aria-controls={moreId}
              onClick={() => setOpen((v) => !v)}
              className="cursor-pointer border-0 bg-transparent p-0 font-body text-xs font-bold text-link"
            >
              {open ? "Show less" : "Learn more"}
            </button>
          </>
        )}
      </p>
      {more && open && (
        <p id={moreId} className="m-0 text-xs text-muted">
          {more}
        </p>
      )}
    </>
  );
}
