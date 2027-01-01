import { SHORTCUTS } from "../lib/shortcuts";

/** The keyboard shortcuts by where they work. */
export function Shortcuts({ className = "" }: { className?: string }) {
  return (
    <div className={className}>
      {SHORTCUTS.map((g) => (
        <section key={g.name} className="mb-4 break-inside-avoid">
          <h3 className="label-b m-0 mb-1.5">{g.name}</h3>
          <dl className="m-0">
            {g.keys.map(([k, does]) => (
              <div key={k} className="flex items-baseline justify-between gap-4 border-b border-rule py-[5px] last:border-0">
                <dt className="num shrink-0 text-[12px] text-bone">{k}</dt>
                <dd className="m-0 text-right text-[13px] leading-[1.4] text-bone-dim">{does}</dd>
              </div>
            ))}
          </dl>
        </section>
      ))}
    </div>
  );
}
