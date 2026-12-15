import { invoke } from "@tauri-apps/api/core";

export interface BrowserSettings {
  serviceId: string | null;
  linkServices: string[];
}

export const getBrowserSettings = () => invoke<BrowserSettings>("get_browser_settings");
export const ensureBrowser = () => invoke<string>("ensure_browser");
export const browserOpen = (input: string) => invoke<void>("browser_open", { input });
export const browserHistory = (action: "back" | "forward" | "reload") => invoke<void>("browser_history", { action });
export const browserLocation = () => invoke<string>("browser_location");
export const setOpenInBrowser = (serviceId: string, enabled: boolean) =>
  invoke<BrowserSettings>("set_open_in_browser", { serviceId, enabled });
