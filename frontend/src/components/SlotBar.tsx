import { ArrowLeftRight, Copy, RotateCcw } from "lucide-react";
import { changedGroups, type SlotId } from "../lib/slots";
import { actions, useStore } from "../lib/store";

const GROUP_NAME: Record<string, string> = { eq: "EQ", fx: "effects", gainDb: "gain", eqAutoGain: "auto-gain", eqSolo: "solo", downmix: "downmix" };

const iconBtn = "grid h-[24px] w-[24px] cursor-pointer place-items-center border border-rule-strong bg-transparent text-mute transition-colors hover:text-bone disabled:cursor-not-allowed disabled:opacity-35";

/** Two memory slots for processing settings: store, recall, copy, swap and reset. */
export function SlotBar() {
  const slots = useStore((s) => s.slots);
  const params = useStore((s) => s.params);
  const ab = useStore((s) => s.ab);
  const edited = !!slots.active && JSON.stringify(slots[slots.active]) !== JSON.stringify(params);
  const changed = changedGroups(slots).map((k) => GROUP_NAME[k] ?? k);

  const slot = (id: SlotId) => {
    const filled = !!slots[id];
    const on = slots.active === id && !ab;
    return (
      <div className="flex items-center">
        <button
          type="button" aria-pressed={on} disabled={!filled}
          title={filled ? `Recall the settings kept in ${id.toUpperCase()}` : `${id.toUpperCase()} is empty`}
          onClick={() => actions.slotRecall(id)}
          className={`h-[24px] min-w-[36px] cursor-pointer border px-2 font-[inherit] text-[11px] tracking-[0.14em] uppercase transition-colors disabled:cursor-not-allowed disabled:opacity-35 ${on ? "border-signal bg-signal/15 text-bone" : "border-rule-strong bg-transparent text-mute hover:text-bone"}`}
        >
          {id.toUpperCase()}{on && edited ? "*" : ""}
        </button>
        <button type="button" title={`Store the current settings in ${id.toUpperCase()}`} onClick={() => actions.slotStore(id)} className="h-[24px] cursor-pointer border border-l-0 border-rule-strong bg-transparent px-1.5 font-[inherit] text-[10px] tracking-[0.12em] uppercase text-mute transition-colors hover:text-bone">
          Set
        </button>
      </div>
    );
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Settings A/B slots">
      {slot("a")}
      {slot("b")}
      <button type="button" className={iconBtn} disabled={!slots.a} title="Copy A to B" aria-label="Copy A to B" onClick={() => actions.slotCopy("a")}><Copy size={12} /></button>
      <button type="button" className={iconBtn} disabled={!slots.a && !slots.b} title="Swap A and B" aria-label="Swap A and B" onClick={() => actions.slotSwap()}><ArrowLeftRight size={12} /></button>
      <button type="button" className={iconBtn} disabled={!slots.a && !slots.b} title="Clear both slots" aria-label="Clear both slots" onClick={() => actions.slotReset()}><RotateCcw size={12} /></button>
      {changed.length > 0 && <span className="label hidden normal-case tracking-[0.04em] xl:inline" title="What differs between A and B">A≠B: {changed.join(", ")}</span>}
      {changed.length > 0 && <span className="label normal-case xl:hidden" title={`A and B differ in: ${changed.join(", ")}`} aria-label={`A and B differ in: ${changed.join(", ")}`}>≠</span>}
    </div>
  );
}
