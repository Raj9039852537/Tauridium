import { invoke } from "@tauri-apps/api/core";

export interface BrowserSettings {
  serviceId: string | null;
  linkServices: string[];
}

export interface BrowserTab {
  key: number;
  url: string;
  title: string;
}

export interface BrowserTabs {
  tabs: BrowserTab[];
  active: number;
}

export type TabAction = "new" | "select" | "close" | "reopen" | "next" | "previous";

export const getBrowserSettings = () => invoke<BrowserSettings>("get_browser_settings");
export const ensureBrowser = () => invoke<string>("ensure_browser");
export const browserOpen = (input: string) => invoke<void>("browser_open", { input });
export const browserNav = (action: "back" | "forward" | "reload") => invoke<void>("browser_nav", { action });
export const browserState = () => invoke<BrowserTabs>("browser_state");
export const browserTab = (action: TabAction, key: number | null = null) =>
  invoke<BrowserTabs>("browser_tab", { action, key });
export const browserFocusBar = () => invoke<void>("browser_focus_bar");
export const setOpenInBrowser = (serviceId: string, enabled: boolean) =>
  invoke<BrowserSettings>("set_open_in_browser", { serviceId, enabled });
