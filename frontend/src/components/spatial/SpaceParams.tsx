// 3D: the scene, its shape, the room, movement and what it plays on.

import { Layers } from "lucide-react";
import { ParamGroup, ParamKnob } from "../../controls";
import { SCENE_LABEL, SCENES, SPACE_TARGETS } from "../../lib/spatial";
import { actions, useStore } from "../../lib/store";
import type { Scene, SpaceMode } from "../../services/types";
import { Segmented } from "../ui";

/** The dots of each scene's button: how many places it uses around the listener. */
const SCENE_DOTS: Record<Scene, [number, number][]> = {
  stage: [[6, 6], [13, 4], [20, 6]],
  wide: [[5, 8], [9, 4], [17, 4], [21, 8]],
  surround: [[6, 5], [13, 3], [20, 5], [6, 17], [20, 17]],
  dome: [[5, 9], [8, 4], [13, 2], [18, 4], [21, 9]],
};

const HINT: Record<SpaceMode["motion"], string> = {
  still: "Parts stay where the scene puts them.",
  drift: "Parts sway a little, slowly.",
  rotate: "The whole scene turns around you.",
};

export function SpaceParams({ mode }: { mode: SpaceMode }) {
  const hrtfOk = useStore((s) => s.hrtf?.available === true);
  const set = (patch: Partial<SpaceMode>) => actions.patchMode(patch);
  return (
    <div className="flex flex-col gap-2.5">
      <div>
        <span className="label mb-1.5 block">Scene</span>
        <div className="grid grid-cols-4 gap-1.5" role="radiogroup" aria-label="Scene">
          {(Object.keys(SCENES) as Scene[]).map((s) => (
            <button
              key={s} type="button" role="radio" aria-checked={mode.scene === s} onClick={() => set({ scene: s, ...SCENES[s] })}
              className="btn !h-[52px] flex-col !gap-0.5 !px-0 aria-checked:border-signal aria-checked:bg-signal-tint aria-checked:text-signal"
            >
              <svg width="26" height="20" viewBox="0 0 26 20" fill="currentColor" aria-hidden>
                {SCENE_DOTS[s].map(([x, y]) => <circle key={`${x}-${y}`} cx={x} cy={y} r="1.6" />)}
                <circle cx="13" cy="12" r="2.4" />
              </svg>
              <span className="label-b">{SCENE_LABEL[s]}</span>
            </button>
          ))}
        </div>
      </div>

      <div className="hair-t pt-2">
        <ParamGroup>
          <ParamKnob size={34} id="mode.space.width" value={mode.width} onChange={(v) => set({ width: v })} />
          <ParamKnob size={34} id="mode.space.height" value={mode.height} onChange={(v) => set({ height: v })} />
          <ParamKnob size={34} id="mode.space.distance" value={mode.distance} onChange={(v) => set({ distance: v })} />
        </ParamGroup>
        <span className="cap">Centre and ambience</span>
        <ParamGroup>
          <ParamKnob size={34} id="mode.space.focus" value={mode.focus} onChange={(v) => set({ focus: v })} />
          <ParamKnob size={34} id="mode.space.around" value={mode.around} onChange={(v) => set({ around: v })} />
          <ParamKnob size={34} id="mode.space.above" value={mode.scene === "dome" ? mode.above : 0} disabled={mode.scene !== "dome"} onChange={(v) => set({ above: v })} />
        </ParamGroup>
      </div>

      <div className="hair-t flex flex-wrap items-start justify-between gap-x-1 gap-y-1.5 pt-2 [&_.seg_button]:!px-[7px]">
        <div className="flex flex-col gap-1">
          <span className="label">Room</span>
          <Segmented id="space-room" value={mode.room} onChange={(room) => set({ room })} options={[{ value: "dry", label: "Dry" }, { value: "studio", label: "Studio" }, { value: "hall", label: "Hall" }]} />
        </div>
        <div className="flex flex-col gap-1">
          <span className="label">Movement</span>
          <Segmented id="space-motion" value={mode.motion} onChange={(motion) => set({ motion })} options={[{ value: "still", label: "Still" }, { value: "drift", label: "Drift" }, { value: "rotate", label: "Rotate" }]} />
        </div>
        {mode.motion === "rotate" ? (
          <div className="flex w-full items-center justify-between gap-2">
            <label className="label flex items-center gap-2">
              One turn takes
              <input
                type="number" className="field !w-[68px]" min={2} max={120} step={1} value={mode.turnSecs} aria-label="One turn takes, seconds"
                onChange={(e) => { const v = Number(e.target.value); if (v >= 2 && v <= 120) set({ turnSecs: v }); }}
              />
              s
            </label>
            <Segmented id="space-direction" value={mode.turnDir} onChange={(turnDir) => set({ turnDir })} options={[{ value: "right", label: "Right" }, { value: "left", label: "Left" }]} />
          </div>
        ) : <p className="cap m-0 w-full">{HINT[mode.motion]}</p>}
      </div>

      <div className="hair-t flex flex-col gap-1.5 pt-2">
        <span className="label">Play on</span>
        <Segmented
          id="space-target" value={mode.target} onChange={(target) => set({ target })}
          options={SPACE_TARGETS.map((value) => ({ value, label: value === "headphones" ? "Headphones" : value, disabled: value === "headphones" && !hrtfOk }))}
        />
        <button type="button" className="btn w-full" onClick={() => actions.openWorkspace()} title="Turn the parts of the file into objects you place yourself">
          <Layers size={12} aria-hidden /> Open in the 3D workspace
        </button>
      </div>
    </div>
  );
}
