import { invoke } from "@tauri-apps/api/core";

export interface BrowserSettings {
  serviceId: string | null;
  linkServices: string[];
}

export interface BrowserTab {
  key: number;
  url: string;
  title: string;
  bookmark?: string | null;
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
export const getServiceTabs = (serviceId: string) => invoke<BrowserTabs>("get_service_tabs", { serviceId });
export const serviceTab = (serviceId: string, action: Exclude<TabAction, "new">, key: number | null = null) =>
  invoke<BrowserTabs>("service_tab", { serviceId, action, key });
export const serviceTabOpen = (serviceId: string, input: string) => invoke<void>("service_tab_open", { serviceId, input });
export const serviceTabNav = (serviceId: string, action: "back" | "forward" | "reload") =>
  invoke<void>("service_tab_nav", { serviceId, action });
export const browserFocusBar = () => invoke<void>("browser_focus_bar");
export const setOpenInBrowser = (serviceId: string, enabled: boolean) =>
  invoke<BrowserSettings>("set_open_in_browser", { serviceId, enabled });

export interface HistoryEntry {
  url: string;
  title: string;
  visits: number;
  last: number;
}

export const browserSuggest = (text: string, limit: number) => invoke<HistoryEntry[]>("browser_suggest", { text, limit });
export const browserForget = (url: string | null) => invoke<void>("browser_forget", { url });
export const browserPanel = (height: number) => invoke<void>("browser_panel", { height });

export interface DefaultBrowserStatus {
  supported: boolean;
  registered: boolean;
}

export const browserTakeExternal = () => invoke<void>("browser_take_external");
export const defaultBrowserStatus = () => invoke<DefaultBrowserStatus>("default_browser_status");
export const registerDefaultBrowser = () => invoke<DefaultBrowserStatus>("register_default_browser");
export const unregisterDefaultBrowser = () => invoke<DefaultBrowserStatus>("unregister_default_browser");
