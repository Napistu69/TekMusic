import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { MiniPlayer } from "./components/MiniPlayer";
import "./styles.css";

const mini = window.location.hash === "#mini";
document.documentElement.dataset.window = mini ? "mini" : "main";
createRoot(document.getElementById("root")!).render(<StrictMode>{mini ? <MiniPlayer /> : <App />}</StrictMode>);
