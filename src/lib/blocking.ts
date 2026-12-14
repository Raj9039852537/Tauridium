import { invoke } from "@tauri-apps/api/core";

export interface AdblockConfig {
  enabled: boolean;
  lists: string[];
  customListUrls: string[];
  localLists: { id: string; name: string }[];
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

export interface HiddenElement {
  host: string;
  selector: string;
  label: string;
}

export const importFilterList = (path: string) => invoke<AdblockStatus>("import_filter_list", { path });
export const getHiddenElements = () => invoke<HiddenElement[]>("get_hidden_elements");
export const restoreHiddenElement = (host: string, selector: string) =>
  invoke<HiddenElement[]>("restore_hidden_element", { host, selector });
export const startElementPicker = (serviceId: string) =>
  invoke<void>("start_element_picker", { serviceId });

export interface UserscriptItem {
  id: string;
  name: string;
  version: string;
  enabled: boolean;
  source: string;
  warnings: string[];
}

export interface UserscriptListing {
  supported: boolean;
  items: UserscriptItem[];
}

export const getUserscripts = () => invoke<UserscriptListing>("get_userscripts");
export const saveUserscript = (id: string | null, source: string) =>
  invoke<UserscriptListing>("save_userscript", { id, source });
export const importUserscript = (path: string) => invoke<UserscriptListing>("import_userscript", { path });
export const setUserscriptEnabled = (id: string, enabled: boolean) =>
  invoke<UserscriptListing>("set_userscript_enabled", { id, enabled });
export const removeUserscript = (id: string) => invoke<UserscriptListing>("remove_userscript", { id });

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
