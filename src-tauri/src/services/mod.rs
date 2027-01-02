//! Service orchestration. Commands share one lifecycle, preserving view identity and sessions.

pub(crate) mod badges;
pub(crate) mod commands;
#[cfg(windows)]
pub(crate) mod context_menu;
mod creation;
pub(crate) mod downloads;
pub(crate) mod hard_reload;
pub(crate) mod lifecycle;
pub(crate) mod navigation;
mod page_tools;
mod shortcuts;
mod storage;
pub(crate) mod suspension;
mod webview;

pub(crate) use badges::{publish_badges, start_badge_poller, stop_recipe_observers, Badges};
pub(crate) use creation::ServiceCreations;
#[cfg(windows)]
pub(crate) use lifecycle::refresh_inactive_service_visibility;
pub(crate) use lifecycle::{hide_service_webviews, service_rect, service_toast_overlay_script};
pub(crate) use shortcuts::SHORTCUT_ACTIONS;
#[cfg(windows)]
pub(crate) use webview::open_service_profile;

#[cfg(test)]
mod tests;
