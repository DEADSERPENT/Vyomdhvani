import type { ReactNode } from "react";

/** A dedicated parameter group (spec 11, 14, 15): a row of knobs that wraps as the panel narrows. */
export function ParamGroup({ children, label, className = "" }: { children: ReactNode; label?: string; className?: string }) {
  return (
    <div role="group" aria-label={label} className={`param-group grid grid-cols-[repeat(auto-fill,minmax(84px,1fr))] justify-items-center gap-x-1 gap-y-3 ${className}`}>
      {children}
    </div>
  );
}
