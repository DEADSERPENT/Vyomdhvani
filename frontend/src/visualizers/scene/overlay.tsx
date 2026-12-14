// All text labels in the scene live in one overlay element owned by the scene wrapper, so they are
// removed together with it when the page changes. (drei's Html otherwise removes each label from the
// canvas's parent on its own, and throws when that parent is already being torn down.)

import { createContext, useContext, type RefObject } from "react";

export const OverlayContext = createContext<RefObject<HTMLDivElement | null> | null>(null);

/** The `portal` prop for drei's Html: the shared overlay, or undefined outside a scene wrapper. */
export function useOverlay(): RefObject<HTMLElement> | undefined {
  const ref = useContext(OverlayContext);
  return (ref ?? undefined) as RefObject<HTMLElement> | undefined;
}
