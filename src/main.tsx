import { createRoot } from "react-dom/client";
import "@fontsource/hanken-grotesk/400.css";
import "@fontsource/hanken-grotesk/600.css";
import "@fontsource/hanken-grotesk/700.css";
import "@fontsource/ibm-plex-mono/400.css";
import "./tokens.css";
import "./components.css";
import "./app.css";
import App from "./App";

createRoot(document.getElementById("root")!).render(<App />);
