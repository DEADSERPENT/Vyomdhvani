import { MotionConfig } from "motion/react";
import { useEffect, type ReactNode } from "react";
import { useStore } from "../lib/store";

/** Applies the motion setting: Windows' own preference, or reduced or full motion regardless of it. */
export function MotionRoot({ children }: { children: ReactNode }) {
  const setting = useStore((s) => s.settings.reduceMotion);
  useEffect(() => {
    document.documentElement.classList.toggle("reduce-motion", setting === "on");
    document.documentElement.classList.toggle("full-motion", setting === "off");
  }, [setting]);
  return <MotionConfig reducedMotion={setting === "on" ? "always" : setting === "off" ? "never" : "user"}>{children}</MotionConfig>;
}
