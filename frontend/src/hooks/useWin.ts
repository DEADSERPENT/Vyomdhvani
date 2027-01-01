import { createContext, useContext } from "react";

/** The window a part of the interface is drawn in: the main one, or the second screen's. Keys, pointer moves, sizes and frames come from there. */
export const WinContext = createContext<Window & typeof globalThis>(window);
export const useWin = () => useContext(WinContext);
