import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import "./styles/index.css";

async function start() {
  // Screenshots and design work in a browser: a pretend backend, only in
  // `vite --mode pretend` and never in the app's build.
  if (import.meta.env.MODE === "pretend") await (await import("./dev/pretend")).pretend();
  createRoot(document.getElementById("root")!).render(<StrictMode><App /></StrictMode>);
}
start();
