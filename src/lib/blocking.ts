import { invoke } from "@tauri-apps/api/core";

export interface AdblockConfig {
  enabled: boolean;
  lists: string[];
  customListUrls: string[];
  customRules: string;
  disabledServices: string[];
}

export interface AdblockStatus {
  supported: boolean;
  config: AdblockConfig;
  ruleCount: number;
  blockedThisSession: number;
  missingLists: string[];
  problems: string[];
}

export interface ExtensionItem {
  id: string;
  name: string;
  version: string;
  enabled: boolean;
  hasOptions: boolean;
  hasPopup: boolean;
  error: string | null;
}

export interface ExtensionListing {
  supported: boolean;
  items: ExtensionItem[];
}

export const getAdblock = () => invoke<AdblockStatus>("get_adblock");
export const setAdblock = (config: AdblockConfig) => invoke<AdblockStatus>("set_adblock", { config });
export const updateFilterLists = () => invoke<AdblockStatus>("update_filter_lists");

export const getExtensions = () => invoke<ExtensionListing>("get_extensions");
export const installExtensionFromStore = (input: string) =>
  invoke<ExtensionListing>("install_extension_from_store", { input });
export const installExtensionFromFolder = (path: string) =>
  invoke<ExtensionListing>("install_extension_from_folder", { path });
export const setExtensionEnabled = (id: string, enabled: boolean) =>
  invoke<ExtensionListing>("set_extension_enabled", { id, enabled });
export const removeExtension = (id: string) => invoke<ExtensionListing>("remove_extension", { id });
export const openExtensionPage = (id: string, popup: boolean, serviceId: string) =>
  invoke<void>("open_extension_page", { id, popup, serviceId });
