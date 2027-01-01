import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { DictationPill } from "./components/DictationPill";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <DictationPill />
  </StrictMode>
);
