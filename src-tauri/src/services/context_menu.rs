//! "Hard reload" in the right-click menu of a page, below the browser's own
//! "Reload". Menus of links, images and selections have no Reload and so get
//! no extra item.

use super::hard_reload::reload_core;
use webview2_com::{
    take_pwstr, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2Environment9,
        ICoreWebView2_11, ICoreWebView2_2, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
    },
};
use windows::core::{w, Interface, PWSTR};

fn offer(
    core: &ICoreWebView2,
    args: &ICoreWebView2ContextMenuRequestedEventArgs,
) -> windows::core::Result<()> {
    // SAFETY: Called by WebView2 on the UI thread with live objects.
    unsafe {
        let items = args.MenuItems()?;
        let mut count = 0;
        items.Count(&mut count)?;
        let mut after = None;
        for index in 0..count {
            let mut name = PWSTR::null();
            items.GetValueAtIndex(index)?.Name(&mut name)?;
            if take_pwstr(name) == "reload" {
                after = Some(index + 1);
                break;
            }
        }
        let Some(position) = after else {
            return Ok(());
        };
        let environment: ICoreWebView2Environment9 =
            core.cast::<ICoreWebView2_2>()?.Environment()?.cast()?;
        let item = environment.CreateContextMenuItem(
            w!("Hard reload (skip cache)"),
            None,
            COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
        )?;
        // The sender is only held while this menu is open.
        let sender = core.clone();
        let mut token = 0;
        item.add_CustomItemSelected(
            &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                reload_core(&sender);
                Ok(())
            })),
            &mut token,
        )?;
        items.InsertValueAtIndex(position, &item)
    }
}

/// Must run on the WebView2 UI thread.
pub(crate) fn install(core: &ICoreWebView2) -> windows::core::Result<()> {
    let mut token = 0;
    // SAFETY: Same thread; the handler is kept alive by WebView2.
    unsafe {
        core.cast::<ICoreWebView2_11>()?.add_ContextMenuRequested(
            &ContextMenuRequestedEventHandler::create(Box::new(move |sender, args| {
                if let (Some(core), Some(args)) = (sender, args) {
                    if let Err(error) = offer(&core, &args) {
                        eprintln!("Unable to add the hard reload item: {error}");
                    }
                }
                Ok(())
            })),
            &mut token,
        )
    }
}
