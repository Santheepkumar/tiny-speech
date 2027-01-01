import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import { SettingsWindow } from "./components/SettingsWindow";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <SettingsWindow />
  </StrictMode>
);
