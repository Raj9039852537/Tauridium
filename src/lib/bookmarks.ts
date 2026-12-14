import { invoke } from "@tauri-apps/api/core";

export interface Bookmark {
  id: string;
  title: string;
  url: string;
}

export const getBookmarks = (serviceId: string) => invoke<Bookmark[]>("get_bookmarks", { serviceId });
/** A null url with a null id bookmarks the page the service is showing. */
export const saveBookmark = (serviceId: string, id: string | null, title: string, url: string | null) =>
  invoke<Bookmark[]>("save_bookmark", { serviceId, id, title, url });
export const removeBookmark = (serviceId: string, id: string) =>
  invoke<Bookmark[]>("remove_bookmark", { serviceId, id });
export const openBookmark = (serviceId: string, id: string) => invoke<void>("open_bookmark", { serviceId, id });
