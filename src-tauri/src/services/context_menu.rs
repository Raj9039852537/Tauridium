//! Extra items in the right-click menu of a page: "Hard reload" under the
//! browser's own "Reload", "Open link in default browser" on links, and
//! "Block element", which starts the element picker of the adblock settings.

use super::hard_reload::reload_core;
use tauri::{AppHandle, Url};
use webview2_com::{
    take_pwstr, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2ContextMenuItemCollection,
        ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2Environment9, ICoreWebView2_11,
        ICoreWebView2_2, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
    },
};
use windows::core::{w, Interface, PCWSTR, PWSTR};

/// Position of the first item whose name satisfies `wanted`.
///
/// # Safety
/// Must be called on the WebView2 UI thread with a live collection.
unsafe fn find(
    items: &ICoreWebView2ContextMenuItemCollection,
    wanted: impl Fn(&str) -> bool,
) -> windows::core::Result<Option<u32>> {
    let mut count = 0;
    items.Count(&mut count)?;
    for index in 0..count {
        let mut name = PWSTR::null();
        items.GetValueAtIndex(index)?.Name(&mut name)?;
        if wanted(&take_pwstr(name)) {
            return Ok(Some(index));
        }
    }
    Ok(None)
}

/// Add one item that runs `action` when chosen.
///
/// # Safety
/// Must be called on the WebView2 UI thread.
unsafe fn insert(
    core: &ICoreWebView2,
    items: &ICoreWebView2ContextMenuItemCollection,
    position: u32,
    label: PCWSTR,
    action: impl Fn() + 'static,
) -> windows::core::Result<()> {
    let environment: ICoreWebView2Environment9 =
        core.cast::<ICoreWebView2_2>()?.Environment()?.cast()?;
    let item = environment.CreateContextMenuItem(
        label,
        None,
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
    )?;
    let mut token = 0;
    item.add_CustomItemSelected(
        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
            action();
            Ok(())
        })),
        &mut token,
    )?;
    items.InsertValueAtIndex(position, &item)
}

fn offer(
    app: &AppHandle,
    service_id: &str,
    core: &ICoreWebView2,
    args: &ICoreWebView2ContextMenuRequestedEventArgs,
) -> windows::core::Result<()> {
    // SAFETY: Called by WebView2 on the UI thread with live objects.
    unsafe {
        let items = args.MenuItems()?;
        let target = args.ContextMenuTarget()?;

        let mut has_link = Default::default();
        target.HasLinkUri(&mut has_link)?;
        let mut link = None;
        if has_link.as_bool() {
            let mut address = PWSTR::null();
            target.LinkUri(&mut address)?;
            link = Url::parse(&take_pwstr(address))
                .ok()
                .filter(|url| matches!(url.scheme(), "http" | "https"));
        }

        if let Some(link) = link {
            let at = find(&items, |name| name.starts_with("openLink"))?.map_or(0, |i| i + 1);
            insert(
                core,
                &items,
                at,
                w!("Open link in default browser"),
                move || {
                    let _ = crate::open_external(link.as_str());
                },
            )?;
        }
        if let Some(reload) = find(&items, |name| name == "reload")? {
            let sender = core.clone();
            insert(
                core,
                &items,
                reload + 1,
                w!("Hard reload (skip cache)"),
                move || reload_core(&sender),
            )?;
        }
        let (app, service_id) = (app.clone(), service_id.to_owned());
        let mut count = 0;
        items.Count(&mut count)?;
        insert(core, &items, count, w!("Block element"), move || {
            crate::adblock::pick_in_service(&app, &service_id);
        })
    }
}

/// Must run on the WebView2 UI thread.
pub(crate) fn install(
    app: AppHandle,
    service_id: String,
    core: &ICoreWebView2,
) -> windows::core::Result<()> {
    let mut token = 0;
    // SAFETY: Same thread; the handler is kept alive by WebView2.
    unsafe {
        core.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |sender, args| {
                if let (Some(core), Some(args)) = (sender, args) {
                    if let Err(error) = offer(&app, &service_id, &core, &args) {
                        eprintln!("Unable to extend the page menu: {error}");
                    }
                }
                Ok(())
            })),
            &mut token,
        )
    }
}
