import { createContext, useContext } from "react";

/** The window a part of the interface is drawn in: the main one, or the second screen's. Keys, pointer moves, sizes and frames come from there. */
export const WinContext = createContext<Window & typeof globalThis>(window);
export const useWin = () => useContext(WinContext);
/** The window an element is drawn in. Its observers report even while the other window is minimised. */
export const winOf = (el: Element) => (el.ownerDocument.defaultView ?? window) as Window & typeof globalThis;
