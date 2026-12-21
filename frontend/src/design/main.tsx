import { createRoot } from "react-dom/client";
import { applyControlTokens } from "../controls/tokens";
import "../styles/index.css";
import { DesignBook } from "./DesignBook";

applyControlTokens();
document.body.style.overflow = "auto";
createRoot(document.getElementById("root")!).render(<DesignBook />);
