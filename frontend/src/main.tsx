import { MotionRoot } from "./components/MotionRoot";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { HardwareDefs } from "./controls/HardwareDefs";
import { applyControlTokens } from "./controls/tokens";
import { actions } from "./lib/store";
import "./styles/index.css";

applyControlTokens();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <MotionRoot>
      <HardwareDefs />
      <App />
    </MotionRoot>
  </StrictMode>,
);

void actions.init();
